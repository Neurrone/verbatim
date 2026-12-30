//! What a `not` may hold: one fact, however many steps lead to it. And where
//! nothing but a `not` is said of a child.

use toml::Value;
use verbatim_rule_types::{Relative, Vocabulary as _};

use crate::advice::outside;
use crate::names::Fact;
use crate::raw::{items, key_path};
use crate::refusal::{Parsed, Report};

/// Refuses a `not` over several facts, which reads as "none of these" and
/// would mean "not all of these". Dots hide them just as well: two lines
/// that begin with `not.parent.` are one `not` over two facts.
pub(crate) fn denies_one(report: &mut Report, denied: &Value, here: &str) -> Parsed<()> {
    let mut controls = Vec::new();
    if !is_several(denied, &mut controls) {
        return Ok(());
    }
    let below = |start: &str| {
        let steps = controls.iter();
        steps.fold(start.to_owned(), |path, step| key_path(&path, step))
    };
    let not = below(&format!("{}not", outside(here, "not")));
    let reason = format!(
        "holds several facts; write `{not}.any-of = [{{ ... }}, {{ ... }}]` if none of them may be \
         true, or `{not}.all-of = [{{ ... }}, {{ ... }}]` if they may not all be true together"
    );
    Err(report.refuse(&below(here), reason))
}

/// Where the facts of a child, whose table is at `path`, can hold by saying
/// only what it is not, or `None` if they always say something that it is.
/// A flag that is `false`, as `is-window-content` can be, is one more way to write a `not`.
pub(crate) fn only_denied(child: &Value, path: &str) -> Option<String> {
    let mut first = None;
    for (key, value) in child.as_table()? {
        let here = key_path(path, key);
        let place = match key.as_str() {
            "not" => Some(here),
            "all-of" => {
                let entries = items(Some(value));
                let is_all = entries
                    .iter()
                    .all(|each| only_denied(each, &here).is_some());
                (!entries.is_empty() && is_all).then_some(here)
            }
            // Any one entry is enough for the child to be found.
            "any-of" => (1_usize..)
                .zip(items(Some(value)))
                .find_map(|(number, each)| only_denied(each, &format!("{here}[{number}]"))),
            _ => {
                let is_flag = matches!(Fact::named(key), Some(Fact::Flag(_)));
                (is_flag && value.as_bool() == Some(false)).then_some(here)
            }
        };
        first = first.or(Some(place?));
    }
    first
}

/// Whether a table of facts holds more than one, itself or at the end of
/// its path, whose steps go into `controls`. A group names its facts apart,
/// and a `not` inside has its own turn.
fn is_several<'a>(value: &'a Value, controls: &mut Vec<&'a str>) -> bool {
    let holds_several = |value: &Value| value.as_table().is_some_and(|table| table.len() > 1);
    let Some((key, inner)) = value.as_table().and_then(|table| table.iter().next()) else {
        return false;
    };
    if holds_several(value) {
        return true;
    }
    if Relative::named(key).is_some() || key == "current-focus" {
        controls.push(key);
        return is_several(inner, controls);
    }
    match Fact::named(key) {
        // Each name with its tests, of which each is a fact.
        Some(Fact::Attributes) => {
            let names = inner.as_table().into_iter().flat_map(toml::Table::values);
            holds_several(inner) || names.into_iter().any(holds_several)
        }
        Some(_) => holds_several(inner),
        None => false,
    }
}
