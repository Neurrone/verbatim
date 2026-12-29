//! A control named by a path of words with dots between them, as an action
//! writes it: `previous`, or `ancestor.first-child`.

use toml::Value;
use verbatim_rule_types::{ControlPath, MOST_STEPS, OneOrMore, Relative, Text, Vocabulary as _};

use crate::names::near;
use crate::raw::items;
use crate::refusal::{Parsed, Report};
use crate::uses::Used;

/// Whether a text says where another text is, so that nobody means it to be
/// spoken: a path that ends in a text, or a text's name with a hyphen.
pub(crate) fn is_of_text(written: &str) -> bool {
    let mut words: Vec<&str> = written.split('.').collect();
    let last = words.pop().unwrap_or_default();
    let is_control = |word: &&str| Relative::named(word).is_some() || *word == "current-focus";
    let is_path = !words.is_empty() && words.iter().all(is_control);
    Text::named(last).is_some() && (is_path || (words.is_empty() && last.contains('-')))
}

/// Reads the steps of a path. `written` is the whole of what the author
/// wrote, for a refusal.
pub(crate) fn steps(
    report: &mut Report,
    words: &[&str],
    written: &str,
    here: &str,
) -> Parsed<Option<ControlPath>> {
    let mut found = Vec::new();
    for word in words {
        if *word == "current-focus" {
            let reason = "cannot name `current-focus`, which belongs to the event";
            return Err(report.refuse(here, reason));
        }
        let Some(step) = Relative::named(word) else {
            let reason = format!(
                "\"{written}\" is not a control: `{word}` is none of {}{}",
                Relative::names().join(", "),
                near(word, &Relative::names())
            );
            return Err(report.unknown(here, &reason));
        };
        report.needs(here, Used::Relative(step));
        found.push(step);
    }
    let Some(found) = OneOrMore::new(found) else {
        return Ok(None);
    };
    ControlPath::new(found).map(Some).ok_or_else(|| {
        let reason = format!(
            "\"{written}\" is too long: a path has at most {MOST_STEPS} steps to a control"
        );
        report.refuse(here, reason)
    })
}

/// Refuses an `ancestor` or `child` that the match does not find exactly
/// once: with none, or with a different one in each alternative, nothing
/// says which control the action means.
pub(crate) fn is_found(
    report: &mut Report,
    path: &ControlPath,
    matched: &Value,
    here: &str,
) -> Parsed<()> {
    let mut within = vec![matched];
    let mut so_far = Vec::new();
    for step in path.steps() {
        let next: Vec<&Value> = within
            .into_iter()
            .flat_map(together)
            .filter_map(|table| table.get(step.name()))
            .collect();
        so_far.push(step.name());
        if matches!(step, Relative::Ancestor | Relative::Child) && next.len() != 1 {
            let named = so_far.join(".");
            let first = if step == Relative::Child {
                let before = named.strip_suffix("child").unwrap_or_default();
                format!(", or name `{before}first-child`")
            } else {
                String::new()
            };
            let reason = if next.is_empty() {
                format!(
                    "names `{named}`, the one that the match finds, and the match looks for none \
                     outside `not` and `any-of`; say there which it is, as in \
                     `{named}.role = \"list\"`{first}"
                )
            } else {
                format!(
                    "names `{named}`, and the match looks for several, one in each entry of its \
                     `all-of`; put their conditions together at the top of the match"
                )
            };
            return Err(report.refuse(here, reason));
        }
        within = next;
    }
    Ok(())
}

/// This table and those that must hold with it, each of its `all-of`.
fn together(table: &Value) -> Vec<&Value> {
    let entries = items(table.get("all-of")).iter().flat_map(together);
    std::iter::once(table).chain(entries).collect()
}
