//! Questions about a table before it is parsed, for the checks that weigh a
//! rule as a whole.

use toml::{Table, Value};
use verbatim_model::objects::{CHILDID_SELF, objid};
use verbatim_rule_types::{Pattern, Relative, Vocabulary as _};

use crate::absence::is_only_absence;
use crate::action::{is_a_word, is_event_word, kind_with};
use crate::names::{Fact, RuleKind};
use crate::refusal::{Refused, Report};

/// A value as a refusal shows it.
pub(crate) fn shown(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), |text| format!("\"{text}\""))
}

/// The place of a key in the table at `path`, as TOML would have its author
/// write it: a key that is not bare stands in quotes, so that one with dots
/// in it is not read as several.
pub(crate) fn key_path(path: &str, key: &str) -> String {
    let is_bare = |each: char| each.is_ascii_alphanumeric() || matches!(each, '-' | '_');
    if !key.is_empty() && key.chars().all(is_bare) {
        format!("{path}.{key}")
    } else {
        format!("{path}.{}", Value::String(key.to_owned()))
    }
}

/// The items of a list, or nothing for any other value.
pub(crate) fn items(value: Option<&Value>) -> &[Value] {
    value.and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// The names a test holds: one, a list, or the lists of its `any-of` and
/// `all-of`.
pub(crate) fn plain_names(value: &Value) -> Vec<&str> {
    let values: Vec<&Value> = if let Some(table) = value.as_table() {
        table.values().flat_map(|part| items(Some(part))).collect()
    } else if let Some(list) = value.as_array() {
        list.iter().collect()
    } else {
        vec![value]
    };
    values.into_iter().filter_map(Value::as_str).collect()
}

/// Whether the format asks for an identifying fact beside this one ("What
/// needs an identifying fact beside it" in the design). A fact keeps its place
/// here whatever it costs at some moment, so that no file that loads is refused
/// for it later.
pub(crate) fn needs_identifying(key: &str, value: &Value) -> bool {
    let fact = Fact::named(key);
    Relative::named(key).is_some()
        || matches!(fact, Some(Fact::ChildCount | Fact::FocusInside))
        || (fact == Some(Fact::Supports)
            && plain_names(value)
                .into_iter()
                .filter_map(Pattern::named)
                .any(|pattern| matches!(pattern, Pattern::Selection | Pattern::Table)))
}

/// What says which controls a rule is about, so that a fact read on demand
/// is not asked of others.
pub(crate) const IDENTIFYING: &[Fact] = &[
    Fact::Role,
    Fact::States,
    Fact::Name,
    Fact::Value,
    Fact::ControlType,
    Fact::AutomationId,
    Fact::UiaClassName,
    Fact::IsWindowContent,
    Fact::Presentation,
    Fact::Attributes,
];

/// What makes a rule for every application quick to find.
const FINDABLE: &[Fact] = &[
    Fact::WindowClass,
    Fact::RawWindowClass,
    Fact::UnwrappedWindowClass,
    Fact::TopLevelWindowClass,
    Fact::ParentWindowClass,
    Fact::UiaClassName,
    Fact::Framework,
    Fact::AutomationId,
    Fact::Activity,
];

/// Whether this test says which controls a rule is about.
pub(crate) fn identifies(key: &str, value: &Value) -> bool {
    Fact::named(key).is_some_and(|fact| IDENTIFYING.contains(&fact))
        && value.as_bool() != Some(false)
        && if Fact::named(key) == Some(Fact::Attributes) {
            let tests = value.as_table().into_iter().flat_map(Table::values);
            tests.into_iter().any(|test| !is_true_of_most(test))
        } else {
            !is_only_absence(value)
        }
}

/// Whether a test of an attribute asks only that it be missing or blank,
/// which is true of nearly every control.
fn is_true_of_most(test: &Value) -> bool {
    let table = test.as_table().filter(|_| is_only_absence(test));
    table.is_some_and(|table| table.values().all(|each| each.as_bool() == Some(true)))
}

/// Whether this test makes a rule quick to find.
pub(crate) fn is_findable(key: &str, value: &Value) -> bool {
    Fact::named(key).is_some_and(|fact| FINDABLE.contains(&fact)) && !is_only_absence(value)
}

/// Whether every way the match can succeed directly tests a fact that is
/// `wanted`.
pub(crate) fn names_directly(value: &Value, wanted: fn(&str, &Value) -> bool) -> bool {
    let Some(table) = value.as_table() else {
        return false;
    };
    let any_of = items(table.get("any-of"));
    table.iter().any(|(key, value)| wanted(key, value))
        || items(table.get("all-of"))
            .iter()
            .any(|each| names_directly(each, wanted))
        || (!any_of.is_empty() && any_of.iter().all(|each| names_directly(each, wanted)))
}

/// Where TOML put a line meant for the rule, in its match or at the top of
/// its action, or `None` if it is in neither.
pub(crate) fn misplaced(rule: &Table, key: &str) -> Option<String> {
    /// Its place in a table of facts at `path`, or one inside it.
    fn in_facts(facts: &Value, path: &str, key: &str) -> Option<String> {
        let table = facts.as_table()?;
        if table.contains_key(key) {
            return Some(format!("{path}.{key}"));
        }
        table.iter().find_map(|(name, inner)| {
            let path = format!("{path}.{name}");
            match name.as_str() {
                "any-of" | "all-of" => (1_usize..)
                    .zip(items(Some(inner)))
                    .find_map(|(number, each)| in_facts(each, &format!("{path}[{number}]"), key)),
                "not" | "current-focus" => in_facts(inner, &path, key),
                _ if Relative::named(name).is_some() => in_facts(inner, &path, key),
                _ => None,
            }
        })
    }
    let in_match = rule
        .get("match")
        .and_then(|matched| in_facts(matched, "match", key));
    in_match.or_else(|| {
        rule.get("action")?.get(key)?;
        Some(format!("action.{key}"))
    })
}

/// Whether a table gives an event both ids of its window's client object,
/// alone or in its `all-of`.
pub(crate) fn has_ids_of_content(value: &Value) -> bool {
    /// Whether the fact must be this number, in any way of writing that.
    fn is_only(value: &Value, number: i64) -> bool {
        let list = value.as_table().and_then(|table| table.get("any-of"));
        let list = list.unwrap_or(value);
        match list.as_array() {
            Some(list) => {
                !list.is_empty() && list.iter().all(|each| each.as_integer() == Some(number))
            }
            None => list.as_integer() == Some(number),
        }
    }
    fn holds(value: &Value, key: &str, number: i64) -> bool {
        let all_of = items(value.get("all-of")).iter();
        value.get(key).is_some_and(|each| is_only(each, number))
            || all_of.into_iter().any(|each| holds(each, key, number))
    }
    holds(value, "object-id", objid::CLIENT.into()) && holds(value, "child-id", CHILDID_SELF.into())
}

/// Refuses a line of the rule that is at `path` in its match or its action.
/// Whoever meets it says the same, so it is refused once.
pub(crate) fn refuse_misplaced(
    report: &mut Report,
    kind: RuleKind,
    path: &str,
    key: &str,
) -> Refused {
    let what = if path.starts_with("action.") {
        "an action"
    } else {
        "a fact"
    };
    let kind = kind.name();
    let reason = if key == "action" {
        format!("is not a fact; write `[{kind}.action]` below the match")
    } else if let Some(of) = kind_with(key) {
        format!(
            "is not a fact; it must stand below `[{}.action]`",
            of.name()
        )
    } else if is_event_word(key) {
        is_a_word(key)
    } else {
        format!("is not {what}; the line `{key} = ...` must stand above `[{kind}.match]`")
    };
    report.refuse(path, reason)
}
