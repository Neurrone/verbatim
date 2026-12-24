//! Questions about a table before it is parsed, for the checks that weigh a
//! rule as a whole.

use toml::{Table, Value};

use crate::names::{Fact, Relative, Vocabulary as _};
use crate::refusal::{Check, Refused, Report};
use crate::rule::Used;

/// A value as a refusal shows it.
pub(crate) fn shown(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), |text| format!("\"{text}\""))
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

/// Where TOML put a line meant for the rule, into its match or its action,
/// or `None` if it is in neither.
pub(crate) fn misplaced(rule: &Table, key: &str) -> Option<String> {
    fn held(value: &Value, key: &str, path: &str) -> Option<String> {
        let table = value.as_table()?;
        if table.contains_key(key) {
            return Some(format!("{path}.{key}"));
        }
        table.iter().find_map(|(part, value)| {
            let path = format!("{path}.{part}");
            if matches!(part.as_str(), "any-of" | "all-of") {
                let mut each = (1_usize..).zip(items(Some(value)));
                return each
                    .find_map(|(number, value)| held(value, key, &format!("{path}[{number}]")));
            }
            let is_group =
                matches!(part.as_str(), "not" | "current-focus") || Relative::named(part).is_some();
            if is_group {
                held(value, key, &path)
            } else {
                None
            }
        })
    }
    let in_match = rule
        .get("match")
        .and_then(|value| held(value, key, "match"));
    let action = rule.get("action").and_then(Value::as_table);
    in_match.or_else(|| {
        let is_there = key != "action" && action.is_some_and(|action| action.contains_key(key));
        is_there.then(|| format!("action.{key}"))
    })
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
    report.refuse(Check::BelowMatch, path, reason)
}
