//! Finds the headings of a file, such as `[[control-rules]]` and
//! `[control-rules.match]`, which a parsed table no longer shows. TOML takes
//! every line below one as the section's, so a line meant for the rule can
//! silently belong to something else.

use std::ops::Range;

use toml::{Table, Value};
use verbatim_rule_types::Vocabulary as _;

use crate::names::RuleKind;

/// A heading.
pub(crate) struct Heading {
    /// Where its name stands in the text.
    pub(crate) name: Range<usize>,
    /// Its name's parts.
    pub(crate) parts: Vec<String>,
    /// The kind of rule its first part names.
    pub(crate) kind: Option<RuleKind>,
    /// The rule it is of, by its place among the rules of its kind from 1; 0
    /// with no `[[control-rules]]` or the like above it.
    pub(crate) rule: usize,
    /// The rule it stands below, or begins, counted in the same way.
    pub(crate) below: Option<(RuleKind, usize)>,
}

impl Heading {
    /// What to write in its place, if it is of another kind than the rule it
    /// stands below.
    pub(crate) fn stray(&self) -> Option<String> {
        let below = self.below?.0.name();
        let (first, rest) = self.parts.split_first()?;
        (first != below && !rest.is_empty()).then(|| {
            let rest = rest.join(".");
            format!("`[{first}.{rest}]` stands below `[[{below}]]`; write `[{below}.{rest}]`")
        })
    }

    /// The name's parts below the match, for a section inside one.
    pub(crate) fn inside_match(&self) -> Option<&[String]> {
        match self.parts.as_slice() {
            [_, table, inside @ ..] if table == "match" && !inside.is_empty() => Some(inside),
            _ => None,
        }
    }
}

/// The headings of a file, up to the first mistake of its TOML.
pub(crate) fn headings(text: &str) -> Vec<Heading> {
    let mut found: Vec<Heading> = Vec::new();
    let mut rest = text.trim_start_matches('\u{feff}');
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            return found;
        }
        let Some(header) = rest.strip_prefix('[') else {
            rest = after(rest, false);
            continue;
        };
        let (is_entry, header) = match header.strip_prefix('[') {
            Some(header) => (true, header),
            None => (false, header),
        };
        rest = after(header, true);
        let start = text.len().saturating_sub(header.len());
        let name = header.strip_suffix(rest).unwrap_or_default();
        let parts = parts(name.trim_end_matches(']'));
        let kind = parts.first().and_then(|first| RuleKind::named(first));
        let mut above = found.iter().rev().filter(|heading| heading.kind == kind);
        let above = above.next().map_or(0, |heading| heading.rule);
        let is_rule = is_entry && parts.len() == 1;
        let rule = above.saturating_add(usize::from(is_rule));
        let below = kind.filter(|_| is_rule).map(|kind| (kind, rule));
        found.push(Heading {
            name: start..start.saturating_add(name.len()),
            rule,
            below: below.or_else(|| found.last()?.below),
            kind,
            parts,
        });
        rest = after(rest, false);
    }
}

/// The parts of a name such as `control-rules.match."a.b"`.
fn parts(name: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut table = format!("{name} = 0").parse::<Table>().ok();
    while let Some((key, value)) = table.and_then(|table| table.into_iter().next()) {
        parts.push(key);
        table = match value {
            Value::Table(inner) => Some(inner),
            Value::String(_)
            | Value::Integer(_)
            | Value::Float(_)
            | Value::Boolean(_)
            | Value::Datetime(_)
            | Value::Array(_) => None,
        };
    }
    parts
}

/// What follows the line that `rest` begins with, and every line its value
/// goes on over; or, `in_name`, what follows the brackets that close a
/// section's name.
fn after(mut rest: &str, in_name: bool) -> &str {
    let mut open = 0_usize;
    while let Some(first) = rest.chars().next() {
        let next = rest.get(first.len_utf8()..).unwrap_or_default();
        rest = match first {
            '"' | '\'' => after_text(rest, first),
            '#' if !in_name => rest.find('\n').map_or("", |end| rest.split_at(end).1),
            ']' if in_name => return next.strip_prefix(']').unwrap_or(next),
            '[' | '{' => {
                open = open.saturating_add(1);
                next
            }
            ']' | '}' => {
                open = open.saturating_sub(1);
                next
            }
            '\n' if open == 0 => return next,
            _ => next,
        };
    }
    rest
}

/// What follows the text in quotes that `rest` begins with.
fn after_text(rest: &str, quote: char) -> &str {
    let long = quote.to_string().repeat(3);
    let mark = if rest.starts_with(&long) {
        long.as_str()
    } else {
        long.split_at(1).0
    };
    let mut inside = rest.strip_prefix(mark).unwrap_or_default();
    loop {
        if let Some(mut next) = inside.strip_prefix(mark) {
            // A long text may end in quotes of its own.
            while mark.len() > 1 && next.starts_with(quote) {
                next = next.strip_prefix(quote).unwrap_or_default();
            }
            return next;
        }
        let mut chars = inside.chars();
        if chars.next() == Some('\\') && quote == '"' {
            chars.next();
        }
        inside = chars.as_str();
        if inside.is_empty() {
            return inside;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_line_that_opens_a_section_is_one() {
        let text = r#"
            applications = ["[control-rules.match.a]", # [control-rules.match.b]
                'x', """
[control-rules.match.c]
\""" """", '''
[control-rules.match.d]
''']
            [event-rules.match.early]
            [[control-rules]] # one
            id = "]"
            [control-rules.match]
            any-of = [
                [1],
                { role = "a" }, # [control-rules.match.e]
            ]
            [[ event-rules ]]
            [[ control-rules ]]
            [control-rules.match."x.y]"] # not alone
            [[control-rules.match.'not'.any-of]]
            [event-rules.match.next]
            [control-rules.action.set]
        "#;
        let found: Vec<(&str, usize, String)> = headings(text)
            .iter()
            .filter_map(|heading| {
                let inside = heading.inside_match()?.join("|");
                Some((heading.kind?.name(), heading.rule, inside))
            })
            .collect();
        let found: Vec<_> = found
            .iter()
            .map(|(kind, rule, inside)| (*kind, *rule, inside.as_str()))
            .collect();
        assert_eq!(
            found,
            [
                ("event-rules", 0, "early"),
                ("control-rules", 2, "x.y]"),
                ("control-rules", 2, "not|any-of"),
                ("event-rules", 1, "next"),
            ]
        );
    }

    #[test]
    fn a_heading_knows_where_its_name_stands() {
        let text = "\u{feff}a = 1\n[[ control-rules ]]\n[control-rules.\"b\"]\n";
        let names: Vec<&str> = headings(text)
            .iter()
            .map(|heading| text.get(heading.name.clone()).unwrap())
            .collect();
        assert_eq!(names, [" control-rules ]]", "control-rules.\"b\"]"]);
    }
}
