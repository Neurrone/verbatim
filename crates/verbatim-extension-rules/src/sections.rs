//! Finds the sections inside a match, such as `[rules.match.parent]`. TOML
//! takes every line below one as the section's, so a line meant for the rule
//! silently belongs to something else. A parsed table no longer shows them.

use toml::{Table, Value};

/// A section inside a match.
pub(crate) struct Section {
    /// The rule it is in, by its place in the file from 1.
    pub(crate) rule: usize,
    /// Its name's parts below the match.
    pub(crate) parts: Vec<String>,
}

/// The sections inside the matches of a file that is good TOML.
pub(crate) fn inside_matches(text: &str) -> Vec<Section> {
    let mut found = Vec::new();
    let mut rule = 0_usize;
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
        let name = header.strip_suffix(rest).unwrap_or_default();
        let parts = parts(name.trim_end_matches(']'));
        let mut words = parts.iter().map(String::as_str);
        match (words.next(), words.next(), words.next()) {
            (Some("rules"), None, _) if is_entry => rule = rule.saturating_add(1),
            (Some("rules"), Some("match"), Some(_)) => found.push(Section {
                rule,
                parts: parts.into_iter().skip(2).collect(),
            }),
            _ => {}
        }
        rest = after(rest, false);
    }
}

/// The parts of a name such as `rules.match."a.b"`.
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
            applications = ["[rules.match.a]", # [rules.match.b]
                'x', """
[rules.match.c]
\""" """", '''
[rules.match.d]
''']
            [[rules]] # one
            id = "]"
            [rules.match]
            any-of = [
                [1],
                { role = "a" }, # [rules.match.e]
            ]
            [[ rules ]]
            [rules.match."x.y]"] # not alone
            [[rules.match.'not'.any-of]]
            [rules.action.set]
        "#;
        let found: Vec<(usize, String)> = inside_matches(text)
            .into_iter()
            .map(|section| (section.rule, section.parts.join("|")))
            .collect();
        assert_eq!(
            found,
            [(2, "x.y]".to_owned()), (2, "not|any-of".to_owned())]
        );
    }
}
