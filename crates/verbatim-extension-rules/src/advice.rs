//! The form a refusal tells its author to write. It must load where the
//! refused one stood, and mean what that was meant to.

use toml::{Table, Value};
use verbatim_rule_types::{Relative, Vocabulary as _};

use crate::denial::only_denied;
use crate::names::Fact;
use crate::raw::key_path;

/// What a fact that says which controls a rule is about may not be.
pub(crate) const NOT_COUNTED: &str =
    "one inside a `not` does not count, nor one with only `missing` or `blank`";

/// Whether this word leads to another control.
pub(crate) fn is_control(word: &str) -> bool {
    Relative::named(word).is_some() || word == "current-focus"
}

/// A place in the match as its author writes it there: from the entry of a
/// list that holds it, or else from the match.
pub(crate) fn written(path: &str) -> &str {
    // Only an attribute's name, which comes last, stands in quotes.
    let bare = path.split('"').next().unwrap_or_default();
    let of_list = bare.rfind("].").map(|place| place.saturating_add(2));
    let start = of_list.or_else(|| path.starts_with("match.").then_some("match.".len()));
    path.get(start.unwrap_or_default()..).unwrap_or(path)
}

/// What leads to the table that holds `key`, which ends `path`: nothing, or
/// words with a dot after each.
pub(crate) fn outside<'p>(path: &'p str, key: &str) -> &'p str {
    let path = written(path);
    path.strip_suffix(key).unwrap_or(path)
}

/// The denial of a fact, for a `not` written after it. `outside` leads to the
/// fact's table, and `fact` is how it is written there.
pub(crate) fn denial(outside: &str, fact: &str) -> String {
    match outside.strip_suffix("child.") {
        Some(before) if before.is_empty() || before.ends_with('.') => format!(
            "`{before}not.child.{fact}` if no child may be so, or `{before}child.all-of = \
             [{{ ... }}, {{ not.{fact} = ... }}]` for one child that other facts describe"
        ),
        Some(_) | None => format!("`{outside}not.{fact}`"),
    }
}

/// Why a `child` of which only a `not` is said is refused, and what to write.
/// `path` is the child's, and `place` where that `not` stands.
pub(crate) fn denied_child(child: &Value, path: &str, place: &str) -> String {
    let before = outside(path, "child");
    let mut others = child.as_table().cloned().unwrap_or_default();
    let denied = others.remove("not");
    // Of facts that are all denials, no list can be made that loads.
    let is_beside = denied.is_some() && only_denied(child, path).is_none();
    if is_beside {
        let denied = Table::from_iter(denied.map(|denied| ("not".to_owned(), denied)));
        return format!(
            "stands beside other facts of that child; for one child that has those and not this, \
             write `{before}child.all-of = [{{ {} }}, {{ {} }}]`",
            lines(&others).join(", "),
            lines(&denied).join(", ")
        );
    }
    let is_false = place.ends_with(".is-window-content");
    let is_denied = |word: &&str| *word == "not";
    if path.split('.').filter(is_denied).count() % 2 == 1 {
        let instead = if is_false {
            "write `is-window-content = true`"
        } else {
            "leave out this `not`"
        };
        return format!(
            "says, inside another `not`, that every child is so, not that no child is; {instead} \
             for that"
        );
    }
    let fact = if is_false {
        ".is-window-content = true"
    } else {
        ""
    };
    let or = if place.get(path.len()..).unwrap_or_default().contains("-of") {
        "; for one child that is something else too, say that beside it"
    } else {
        ""
    };
    format!(
        "says that some child is not so, not that no child is; write `{before}not.child{fact}` \
         for that{or}"
    )
}

/// The lines of a table, each path with its dots.
fn lines(table: &Table) -> Vec<String> {
    fn add(table: &Table, path: &str, lines: &mut Vec<String>) {
        for (key, value) in table {
            let path = key_path(path, key);
            if let Some(inner) = value.as_table().filter(|inner| !inner.is_empty()) {
                add(inner, &path, lines);
            } else {
                let path = path.strip_prefix('.').unwrap_or(&path);
                lines.push(format!("{path} = {value}"));
            }
        }
    }
    let mut found = Vec::new();
    add(table, "", &mut found);
    found
}

/// What to write for two lines of a match with one key.
pub(crate) fn of_two_lines(key: &str) -> String {
    let words: Vec<&str> = key.split('.').map(str::trim).collect();
    if words.first() == Some(&"kind") {
        return "write its kinds in one list, `kind = [..., ...]`".to_owned();
    }
    // One list for the control, since each entry of one around it would look
    // for a control of its own.
    let controls = words.iter().take_while(|word| is_control(word)).count();
    let (controls, fact) = words.split_at(controls);
    // A child that is only not so is refused, so its `not` comes first.
    let is_denied_child = controls.last() == Some(&"child") && fact.first() == Some(&"not");
    let (controls, fact) = match controls.split_last() {
        Some((child, before)) if is_denied_child => {
            let denied = fact.iter().skip(1);
            (
                before,
                ["not", child].into_iter().chain(denied.copied()).collect(),
            )
        }
        _ => (controls, fact.to_vec()),
    };
    let fact = fact.join(".");
    if fact.is_empty() {
        return format!("write each of its conditions with dots, as in `{key}.role = ...`");
    }
    let outside = match controls {
        [] => String::new(),
        [..] => format!("{}.", controls.join(".")),
    };
    format!(
        "write `{outside}any-of = [{{ {fact} = ... }}, {{ {fact} = ... }}]` if either may be \
         true, or `{outside}all-of` with the same list if both must be"
    )
}

/// The facts of which a rule for every application names one, each saying where to
/// look for its control.
pub(crate) fn one_of_findable() -> String {
    let findable = Fact::all().filter(|fact| fact.row().says.is_where());
    let names: Vec<_> = findable.map(Fact::name).collect();
    format!("one of {}; {NOT_COUNTED}", names.join(", "))
}

/// How a rule that reads another control says which controls it is about, of
/// the facts it can name.
pub(crate) fn by_one_of_identifying(is_known: impl Fn(Fact) -> bool) -> String {
    let known = Fact::all().filter(|fact| fact.row().says.is_which() && is_known(*fact));
    let names: Vec<String> = known
        .map(|fact| {
            let is_true = if fact == Fact::IsWindowContent {
                " = true"
            } else {
                ""
            };
            format!("{}{is_true}", fact.name())
        })
        .collect();
    let one_of = if names.len() == 1 { "" } else { "one of " };
    format!("by {one_of}{}; {NOT_COUNTED}", names.join(", "))
}
