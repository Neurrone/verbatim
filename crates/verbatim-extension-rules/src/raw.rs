//! Questions about a table before it is parsed, for the checks that weigh a
//! rule as a whole.

use toml::{Table, Value};

use crate::names::{Fact, Relative, Vocabulary as _};
use crate::refusal::{Refused, Report};
use crate::rule::Used;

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
fn plain_names(value: &Value) -> Vec<&str> {
    let values: Vec<&Value> = if let Some(table) = value.as_table() {
        table.values().flat_map(|part| items(Some(part))).collect()
    } else if let Some(list) = value.as_array() {
        list.iter().collect()
    } else {
        vec![value]
    };
    values.into_iter().filter_map(Value::as_str).collect()
}

/// The relatives this test needs, itself or as a missing one.
pub(crate) fn relatives(key: &str, value: &Value) -> Vec<Relative> {
    match Relative::named(key) {
        Some(relative) => vec![relative],
        None if key == "missing" => plain_names(value)
            .into_iter()
            .filter_map(Relative::named)
            .collect(),
        None => Vec::new(),
    }
}

/// Whether testing this fact costs a read that Verbatim would not make
/// anyway.
pub(crate) fn is_on_demand(key: &str, value: &Value) -> bool {
    let fact = Fact::named(key);
    !relatives(key, value).is_empty()
        || fact.is_some_and(|fact| Used::Fact(fact).on_demand().is_some())
        || (fact == Some(Fact::Supports)
            && plain_names(value)
                .into_iter()
                .filter_map(crate::names::Pattern::named)
                .any(crate::names::Pattern::is_read_on_demand))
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
}

/// Whether this test makes a rule quick to find.
pub(crate) fn is_findable(key: &str, _: &Value) -> bool {
    Fact::named(key).is_some_and(|fact| FINDABLE.contains(&fact))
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

/// Where TOML put a line meant for the rule, at the top of its match or its
/// action, or `None` if it is in neither.
pub(crate) fn misplaced(rule: &Table, key: &str) -> Option<String> {
    let holds = |part: &str| {
        let table = rule.get(part).and_then(Value::as_table);
        table.is_some_and(|table| table.contains_key(key))
    };
    let part = ["match", "action"].into_iter().find(|part| holds(part))?;
    Some(format!("{part}.{key}"))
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
    holds(value, "object-id", -4) && holds(value, "child-id", 0)
}

/// Refuses a line of the rule that is at `path` in its match or its action.
/// Whoever meets it says the same, so it is refused once.
pub(crate) fn refuse_misplaced(report: &mut Report, path: &str, key: &str) -> Refused {
    let what = if path.starts_with("action.") {
        "an action"
    } else {
        "a fact"
    };
    let reason = format!("is not {what}; the line `{key} = ...` must stand above `[rules.match]`");
    report.refuse(path, reason)
}
