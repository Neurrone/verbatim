//! The rules on a line of prose, and what a symbol or a figure is looked up in.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use super::change::{outside_spans, span_ranges};
use super::{AMENDED, ASCII_ARROWS, Corpus, DESIGNS, EXTENSIONS, Pattern, UNITS};
use crate::{docs, waits};

/// Which of the patterns that only some prose is read for a line of
/// prose is read for.
#[derive(Clone, Copy)]
pub(super) struct Reads {
    /// Backticked repository paths.
    pub(super) paths: bool,
    /// Backticked symbols.
    pub(super) symbols: bool,
    /// Figures.
    pub(super) figures: bool,
}

/// The hits of one line of prose, a Markdown line or a Rust comment:
/// paths and symbols in its code spans, and amendments, arrows and figures
/// outside them, each as `reads` says.
pub(super) fn prose_hits(line: &str, reads: Reads, corpus: &Corpus) -> Vec<(Pattern, String)> {
    let mut hits = Vec::new();
    for (start, end) in span_ranges(line) {
        let span = line[start..end].trim();
        let ticks = line[end..].bytes().take_while(|&byte| byte == b'`').count();
        let planned = line[end + ticks..].starts_with(docs::PLANNED);
        if let Some(path) = docs::repository_path(span) {
            if reads.paths && !planned && !corpus.exists(path) {
                hits.push((Pattern::MissingPath, format!("`{path}`")));
            }
        } else if reads.symbols
            && let Some(last) = symbol_name(span)
            && !corpus.identifiers.contains(last)
        {
            hits.push((
                Pattern::UnknownSymbol,
                format!("`{span}`: `{last}` is in no tracked Rust or Python file"),
            ));
        }
    }
    let prose = outside_spans(line).replace("<!--", " ").replace("-->", " ");
    if let Some(note) = dated_amendment(&prose) {
        hits.push((Pattern::DatedAmendment, note));
    }
    if let Some(arrow) = arrow(&prose) {
        hits.push((Pattern::Arrow, format!("{arrow:?}")));
    }
    if reads.figures {
        for figure in figures_of(&prose) {
            if !figure_found(&figure, corpus) {
                hits.push((
                    Pattern::UntestedFigure,
                    format!("{} {}", figure.number, figure.unit),
                ));
            }
        }
    }
    hits
}

/// The catch-all error arm in `code`, stripped of comments and strings.
pub(super) fn catch_all_error_arm(code: &str) -> Option<String> {
    let mut rest = code;
    while let Some(at) = rest.find("Err(") {
        let before = rest[..at].chars().next_back();
        let inside = &rest[at + 4..];
        rest = inside;
        if before.is_some_and(|character| character.is_alphanumeric() || character == '_') {
            continue;
        }
        let Some(close) = inside.find(')') else {
            continue;
        };
        let binding = inside[..close].trim();
        let ignored = binding == ".."
            || (binding.starts_with('_')
                && binding
                    .chars()
                    .all(|character| character.is_alphanumeric() || character == '_'));
        // A guarded arm matches only the errors its guard names.
        let guarded = inside[close + 1..].trim_start().starts_with("if ");
        if ignored && !guarded {
            return Some(format!(
                "`Err({binding})`: match the errors by name, or pass the error up"
            ));
        }
    }
    None
}

/// Whether `file` may name the crates to be deleted: a file of one of them,
/// a crate guide of one, the roadmap, which lists them, or a design, which
/// says what its build replaces.
pub(super) fn doomed_exempt(file: &str, doomed: &[String]) -> bool {
    file.starts_with("docs/roadmap")
        || file.starts_with(DESIGNS)
        || doomed.iter().any(|name| {
            crate::waits::CRATE_FOLDERS
                .iter()
                .any(|folder| file.starts_with(&format!("{folder}/{name}/")))
                || file == format!("books/dev/src/reference/crates/{name}.md")
        })
}

/// The crates of `doomed` that `text` names, as a folder, a package or a
/// Rust path, and not as the start of a longer name.
pub(super) fn doomed_cited<'a>(text: &str, doomed: &'a [String]) -> Vec<&'a str> {
    let is_name =
        |character: char| character.is_alphanumeric() || character == '_' || character == '-';
    doomed
        .iter()
        .filter(|name| {
            let snake = name.replace('-', "_");
            [name.as_str(), snake.as_str()].iter().any(|form| {
                text.match_indices(form).any(|(at, _)| {
                    let before = text[..at].chars().next_back();
                    let after = text[at + form.len()..].chars().next();
                    !before.is_some_and(is_name) && !after.is_some_and(is_name)
                })
            })
        })
        .map(String::as_str)
        .collect()
}

pub(super) fn doomed_detail(name: &str) -> String {
    format!(
        "`{name}`: the roadmap's \"Replaced and removed\" deletes it, so cite Microsoft's documentation, NVDA or the parity entry"
    )
}

/// The literal text of each string on a line of code, cut at format
/// placeholders, each piece of at least three characters with a letter.
pub(super) fn string_fragments(code: &str) -> Vec<&str> {
    let mut fragments = Vec::new();
    let mut rest = code;
    while let Some(open) = rest.find('"') {
        let body = &rest[open + 1..];
        let mut escaped = false;
        let mut close = None;
        for (at, character) in body.char_indices() {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == '"' {
                close = Some(at);
                break;
            }
        }
        let Some(close) = close else {
            break;
        };
        for piece in body[..close].split(['{', '}']).step_by(2) {
            let piece = piece.trim();
            if piece.chars().count() >= 3 && piece.chars().any(char::is_alphabetic) {
                fragments.push(piece);
            }
        }
        rest = &body[close + 1..];
    }
    fragments
}

/// The last part of a code span shaped as a symbol: a Rust path, a
/// dotted name that is not a file's, a call, or a snake-case or camel-case
/// name; `None` for any other span.
fn symbol_name(span: &str) -> Option<&str> {
    let call = span.strip_suffix("()");
    let body = call.unwrap_or(span);
    let parts: Vec<&str> = if body.contains("::") {
        body.split("::").collect()
    } else {
        body.split('.').collect()
    };
    let identifier = |part: &str| {
        part.chars()
            .next()
            .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
            && part
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || character == '_')
    };
    if !parts.iter().all(|part| identifier(part)) {
        return None;
    }
    let last = *parts.last()?;
    let dotted = parts.len() > 1 && !body.contains("::");
    if dotted && EXTENSIONS.contains(&last) {
        return None;
    }
    let camel = body
        .as_bytes()
        .windows(2)
        .any(|pair| pair[0].is_ascii_lowercase() && pair[1].is_ascii_uppercase());
    let shaped = parts.len() > 1 || call.is_some() || camel || body.trim_matches('_').contains('_');
    shaped.then_some(last)
}

/// Every identifier of `text`.
pub(super) fn identifiers(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|character: char| !(character.is_ascii_alphanumeric() || character == '_'))
        .filter(|word| {
            word.chars()
                .next()
                .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        })
        .map(str::to_owned)
}

/// Adds the identifiers of every Python file under `folder`.
pub(super) fn add_python_identifiers(
    folder: &Path,
    identifiers_seen: &mut HashSet<String>,
) -> Result<(), String> {
    let entries = fs::read_dir(folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    for entry in entries {
        let path = entry
            .map_err(|error| format!("{}: {error}", folder.display()))?
            .path();
        if path.is_dir() {
            add_python_identifiers(&path, identifiers_seen)?;
        } else if path.extension().is_some_and(|extension| extension == "py")
            && let Ok(text) = fs::read_to_string(&path)
        {
            identifiers_seen.extend(identifiers(&text));
        }
    }
    Ok(())
}

/// The first date of `prose` written as an amendment note, with the words
/// before it.
fn dated_amendment(prose: &str) -> Option<String> {
    let bytes = prose.as_bytes();
    let is_date = |at: usize| {
        let shape = b"dddd-dd-dd";
        at + shape.len() <= bytes.len()
            && shape.iter().enumerate().all(|(offset, &kind)| {
                let byte = bytes[at + offset];
                if kind == b'd' {
                    byte.is_ascii_digit()
                } else {
                    byte == kind
                }
            })
            && (at == 0 || !bytes[at - 1].is_ascii_digit())
    };
    for at in (0..bytes.len()).filter(|&at| is_date(at)) {
        let before = prose[..at].to_lowercase();
        let mut lead = before
            .trim_end()
            .trim_end_matches(['(', ':', '*'])
            .trim_end();
        for joiner in [" on", " in"] {
            if let Some(stripped) = lead.strip_suffix(joiner) {
                lead = stripped.trim_end();
            }
        }
        let lead = lead.trim_end_matches([':', '*']);
        if let Some(word) = AMENDED.iter().find(|word| {
            lead.strip_suffix(**word)
                .is_some_and(|start| !start.chars().next_back().is_some_and(char::is_alphanumeric))
        }) {
            return Some(format!("{word} {}", &prose[at..at + 10]));
        }
    }
    None
}

/// The first arrow of `prose`.
fn arrow(prose: &str) -> Option<String> {
    if let Some(found) = ASCII_ARROWS.iter().find(|arrow| prose.contains(**arrow)) {
        return Some((*found).to_owned());
    }
    prose
        .chars()
        .find(|&character| {
            ('\u{2190}'..='\u{21FF}').contains(&character)
                || ('\u{27F0}'..='\u{27FF}').contains(&character)
                || ('\u{2900}'..='\u{297F}').contains(&character)
                || ('\u{2500}'..='\u{257F}').contains(&character)
        })
        .map(String::from)
}

/// A figure: a number written with a unit.
#[derive(Debug, PartialEq)]
struct Figure {
    number: String,
    unit: &'static str,
}

/// The figures of `prose`.
fn figures_of(prose: &str) -> Vec<Figure> {
    let mut figures = Vec::new();
    let bytes = prose.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        let starts_number = bytes[at].is_ascii_digit()
            && (at == 0
                || !(bytes[at - 1].is_ascii_alphanumeric()
                    || bytes[at - 1] == b'.'
                    || bytes[at - 1] == b'-'));
        if !starts_number {
            at += 1;
            continue;
        }
        let mut end = at;
        while end < bytes.len()
            && (bytes[end].is_ascii_digit()
                || (matches!(bytes[end], b'.' | b',' | b'_')
                    && bytes.get(end + 1).is_some_and(u8::is_ascii_digit)))
        {
            end += 1;
        }
        let number = &prose[at..end];
        let rest = &prose[end..];
        let rest = rest.strip_prefix(' ').unwrap_or(rest);
        let unit = UNITS
            .iter()
            .filter(|unit| {
                rest.starts_with(**unit)
                    && !rest[unit.len()..]
                        .chars()
                        .next()
                        .is_some_and(char::is_alphanumeric)
            })
            .max_by_key(|unit| unit.len());
        if let Some(unit) = unit {
            figures.push(Figure {
                number: number.to_owned(),
                unit,
            });
        }
        at = end.max(at + 1);
    }
    figures
}

/// `number`'s canonical form: its value without separators or trailing
/// zeros.
fn canonical(value: f64) -> String {
    let rounded = (value * 1e6).round() / 1e6;
    format!("{rounded}")
}

/// `number` written with separators, as a value.
fn value_of(number: &str) -> Option<f64> {
    number.replace([',', '_'], "").parse().ok()
}

/// Whether `figure` is a number literal of test code, in its unit or the
/// next larger or smaller one, or is written with its unit under
/// `experiments/`.
fn figure_found(figure: &Figure, corpus: &Corpus) -> bool {
    let Some(value) = value_of(&figure.number) else {
        return false;
    };
    let in_tests = [value, value * 1000.0, value / 1000.0]
        .into_iter()
        .any(|scaled| corpus.test_numbers.contains(&canonical(scaled)));
    in_tests
        || [" ", ""].iter().any(|space| {
            corpus
                .experiments
                .contains(&format!("{}{space}{}", figure.number, figure.unit))
        })
}

/// The number literals of the test code of one Rust file, canonical.
pub(super) fn test_numbers(path: &Path, text: &str) -> Vec<String> {
    let whole = waits::is_test_file(path);
    let marks = if whole {
        Vec::new()
    } else {
        waits::cfg_test_lines(text)
    };
    let mut numbers = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if !whole && !marks.get(index).copied().unwrap_or(false) {
            continue;
        }
        for figure in line.split(|character: char| {
            !(character.is_ascii_alphanumeric() || character == '.' || character == '_')
        }) {
            let digits: String = figure
                .trim_end_matches(|character: char| {
                    character.is_ascii_alphabetic() || character == '_'
                })
                .chars()
                .take_while(|character| {
                    character.is_ascii_digit() || *character == '.' || *character == '_'
                })
                .collect();
            if let Some(value) = value_of(digits.trim_end_matches('.')) {
                numbers.push(canonical(value));
            }
        }
    }
    numbers
}
