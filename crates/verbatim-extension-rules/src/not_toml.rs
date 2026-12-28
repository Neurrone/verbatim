//! What is wrong with a text that is not TOML, in words an author can act on.

use toml::de::{DeTable, Error};
use verbatim_rule_types::Vocabulary as _;

use crate::advice::{is_control, of_two_lines};
use crate::file::needs_heading;
use crate::names::{Fact, RuleKind};
use crate::refusal::{Refused, Report, RuleName};
use crate::rule_parser::instead_of_section;
use crate::sections::Heading;

/// Refuses a file for one mistake of its TOML. `read` is what could be read
/// of it, and `headings` those above the mistake at least.
pub(crate) fn refuse_not_toml(
    report: &mut Report,
    text: &str,
    headings: &[Heading],
    read: &DeTable<'_>,
    error: &Error,
) -> Refused {
    let Some(twice) = written_twice(text, headings, error) else {
        return report.refuse("", not_toml(text, error));
    };
    report.rule = twice.rule.and_then(|(kind, number)| {
        let mut rules = read.get(kind.name())?.get_ref().as_array()?.iter();
        let rule = rules.nth(number.checked_sub(1)?)?.get_ref().as_table()?;
        let id = rule.get("id").and_then(|id| id.get_ref().as_str());
        Some(match id {
            Some(id) if !id.is_empty() => RuleName::Id(id.to_owned()),
            Some(_) | None => RuleName::Number(kind, number),
        })
    });
    let start = error.span().map_or(0, |span| span.start);
    let refused = report.refuse("", at(text, start, &twice.reason));
    report.rule = None;
    refused
}

/// Something a file may have once.
struct Twice {
    /// The rule it is in.
    rule: Option<(RuleKind, usize)>,
    reason: String,
}

/// The mistake, if it is a line or a section that stands there already.
fn written_twice(text: &str, headings: &[Heading], error: &Error) -> Option<Twice> {
    let message = error.message();
    if message != "duplicate key" && !message.starts_with("cannot extend value") {
        return None;
    }
    let span = error.span()?;
    let above = headings.iter().rev();
    let above = above
        .into_iter()
        .find(|heading| heading.name.start <= span.start);
    let kind = above.and_then(|heading| heading.kind);
    let rule = above.and_then(|heading| Some((heading.kind?, heading.rule)));
    if let Some((heading, kind)) = above.zip(kind)
        && heading.name.contains(&span.start)
    {
        // A section above it has no rule, or it has no brackets enough.
        if heading.parts.len() == 1 || heading.rule == 0 {
            return Some(Twice {
                rule: None,
                reason: needs_heading(kind, headings),
            });
        }
        if let Some(reason) = heading.stray() {
            let rule = heading.below;
            return Some(Twice { rule, reason });
        }
        let name = heading.parts.join(".");
        let reason = match instead_of_section(heading) {
            Some((_, instead)) => format!("the rule has a second `[{name}]`; {instead}"),
            None => format!(
                "the rule has a second `[{name}]`; write the lines of both below one, or \
                 `[[{}]]` above it if it is another rule's",
                kind.name()
            ),
        };
        return Some(Twice { rule, reason });
    }
    // A fact with a value cannot take a test too: the fact is what is twice.
    let is_extended = message != "duplicate key";
    let key = whole_key(text, span.start, span.end, is_extended);
    let is_in_match = above.is_some_and(|heading| {
        heading.parts.get(1).is_some_and(|part| part == "match") || key.starts_with("match.")
    });
    let key = key.strip_prefix("match.").unwrap_or(&key);
    let first = key.split('.').next().unwrap_or_default().trim();
    let is_of_match = Fact::named(first).is_some()
        || is_control(first)
        || matches!(first, "any-of" | "all-of" | "not");
    let reason = if is_in_match && is_of_match {
        format!("`{key}` is written twice; {}", of_two_lines(key))
    } else {
        format!("`{key}` is written twice")
    };
    Some(Twice { rule, reason })
}

/// The whole of a dotted key of which a part stands at `start` to `end`, or
/// all to `end` if `is_cut`.
fn whole_key(text: &str, start: usize, end: usize, is_cut: bool) -> String {
    let before = text.get(..start).unwrap_or_default();
    let is_of_key = |each: char| each.is_alphanumeric() || "-_.\"' \t".contains(each);
    let from = before.trim_end_matches(is_of_key).len();
    let line = text.get(from..).unwrap_or_default();
    let length = line
        .char_indices()
        .find(|(place, each)| {
            from.saturating_add(*place) >= end && (is_cut || matches!(each, '=' | '\n'))
        })
        .map_or(line.len(), |(place, _)| place);
    line.get(..length).unwrap_or_default().trim().to_owned()
}

/// What is wrong at this place of the text.
fn at(text: &str, place: usize, what: &str) -> String {
    let before = text.get(..place).unwrap_or(text);
    let line = before.matches('\n').count().saturating_add(1);
    let of_line = before.rsplit('\n').next().unwrap_or_default();
    let of_line = of_line.trim_start_matches('\u{feff}');
    let column = of_line.chars().count().saturating_add(1);
    format!("line {line}, column {column} is not valid TOML: {what}")
}

/// What is wrong with a text that is not TOML, and where: the library's own
/// message is a drawing of several lines.
fn not_toml(text: &str, error: &Error) -> String {
    let message = error.message().replace('\n', " ");
    let Some(span) = error.span() else {
        return format!("the file is not valid TOML: {message}");
    };
    let start = span.start;
    let word = text.get(span).unwrap_or_default();
    // It takes a bare word for the start of the value it looks most like.
    let is_bare = [
        "string values must be quoted",
        "invalid float",
        "invalid boolean",
    ]
    .iter()
    .any(|start| message.starts_with(start));
    let what = if is_bare && word.is_empty() {
        "a value is missing here".to_owned()
    } else if is_bare && matches!(word.to_lowercase().as_str(), "true" | "false") {
        format!("`{word}` must be written `{}`", word.to_lowercase())
    } else if is_bare {
        format!("`{word}` is not a value; a text must stand in straight quotes, \"like this\"")
    } else if message.starts_with("missing escaped value") {
        r"the `\` before it must be written `\\`".to_owned()
    } else {
        message
    };
    at(text, start, &what)
}
