//! The change the check reads: its tracked files, its added lines, and where
//! each line's code and prose are.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use super::prose::{add_python_identifiers, identifiers, test_numbers};
use super::{Corpus, EXPERIMENTS, Hit, NVDA_SPEECH, Pattern, REMOVED_HEADING, ROADMAP, is_source};

/// Reads every file of `tracked` into `corpus`, and NVDA's source's
/// identifiers when it is checked out, returning the merge-conflict
/// markers found.
pub(super) fn read_tracked(
    root: &Path,
    tracked: &[&str],
    corpus: &mut Corpus,
) -> Result<Vec<Hit>, String> {
    let mut hits = Vec::new();
    for file in tracked {
        let path = root.join(file);
        if !path.is_file() {
            // A submodule, or a file deleted in the working tree.
            continue;
        }
        let bytes = fs::read(&path).map_err(|error| format!("{file}: {error}"))?;
        hits.extend(merge_markers(file, &bytes));
        corpus.files.insert((*file).to_owned());
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };
        let is_experiment = file.starts_with(EXPERIMENTS);
        if is_experiment {
            corpus.experiments.push_str(&text);
            corpus.experiments.push('\n');
        }
        if is_experiment || file.ends_with(&format!("/{NVDA_SPEECH}")) {
            corpus.captures.push_str(&text);
            corpus.captures.push('\n');
        }
        if is_source(file) {
            corpus.identifiers.extend(identifiers(&text));
        }
        if Path::new(file)
            .extension()
            .is_some_and(|extension| extension == "rs")
        {
            corpus
                .test_numbers
                .extend(test_numbers(Path::new(file), &text));
        }
    }
    let nvda_source = root.join("nvda").join("source");
    if nvda_source.is_dir() {
        add_python_identifiers(&nvda_source, &mut corpus.identifiers)?;
    } else {
        println!(
            "xtask selfcheck: NVDA's source is not checked out, so a symbol of NVDA's alone is a prompt"
        );
    }
    Ok(hits)
}

/// The arguments of the `git diff` whose added lines [`added_lines`]
/// reads: no context, no renames, and the prefixes it reads, whatever the
/// user's `diff.noprefix` or `diff.mnemonicPrefix` say.
pub(super) fn diff_arguments(base: &str) -> [&str; 11] {
    [
        "-c",
        "core.quotePath=false",
        "diff",
        "-U0",
        "--no-renames",
        "--no-color",
        "--no-ext-diff",
        "--src-prefix=a/",
        "--dst-prefix=b/",
        base,
        "--",
    ]
}

/// The lines each file gains in `diff`, a `git diff -U0` with the
/// prefixes `a/` and `b/`, by file and line number in the new file. A
/// file's header runs from its `diff --git` line to its first hunk, so a
/// changed line whose text starts as a header's does is not read as one.
pub(super) fn added_lines(diff: &str) -> BTreeMap<String, BTreeSet<usize>> {
    let mut added: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
    let mut file: Option<String> = None;
    let mut in_header = false;
    for line in diff.lines() {
        if line.starts_with("diff --git ") {
            in_header = true;
            file = None;
        } else if in_header && let Some(path) = line.strip_prefix("+++ ") {
            file = path.strip_prefix("b/").map(str::to_owned);
        } else if let Some(hunk) = line.strip_prefix("@@ ")
            && let Some(file) = &file
            && let Some(new) = hunk.split(' ').find_map(|part| part.strip_prefix('+'))
        {
            let (start, count) = match new.split_once(',') {
                Some((start, count)) => (start.parse::<usize>(), count.parse::<usize>()),
                None => (new.parse::<usize>(), Ok(1)),
            };
            in_header = false;
            if let (Ok(start), Ok(count)) = (start, count) {
                added
                    .entry(file.clone())
                    .or_default()
                    .extend(start..start + count);
            }
        }
    }
    added
}

/// The crates the roadmap's "Replaced and removed" list deletes: each
/// crate whose folder, `crates/<name>` and nothing below it, is a code
/// span of an item's subject (its text before the first colon outside
/// brackets and code spans) in an item that says it is deleted or
/// replaced whole.
pub(super) fn doomed_crates(roadmap: &str) -> Result<Vec<String>, String> {
    let start = roadmap
        .find(REMOVED_HEADING)
        .ok_or_else(|| format!("{ROADMAP} has no {REMOVED_HEADING:?}"))?;
    let section = &roadmap[start + REMOVED_HEADING.len()..];
    let section = section.find("\n#").map_or(section, |end| &section[..end]);
    let mut crates = Vec::new();
    for line in section.lines() {
        let Some(item) = line
            .strip_prefix("- [ ] ")
            .or_else(|| line.strip_prefix("- [x] "))
        else {
            continue;
        };
        if !(item.contains("delete") || item.contains("replaced whole")) {
            continue;
        }
        for span in code_spans(subject(item)) {
            if let Some(name) = span
                .strip_prefix("crates/")
                .or_else(|| span.strip_prefix("old/"))
                && !name.is_empty()
                && !name.contains('/')
                && !crates.iter().any(|known| known == name)
            {
                crates.push(name.to_owned());
            }
        }
    }
    Ok(crates)
}

/// An item's subject: its text before the first `: ` outside brackets and
/// code spans.
fn subject(item: &str) -> &str {
    let mut depth = 0_i32;
    let mut in_code = false;
    for (at, character) in item.char_indices() {
        match character {
            '`' => in_code = !in_code,
            '(' if !in_code => depth += 1,
            ')' if !in_code => depth -= 1,
            ':' if !in_code && depth == 0 && item[at + 1..].starts_with(' ') => {
                return &item[..at];
            }
            _ => {}
        }
    }
    item
}

/// The code spans of one line, each the text between a run of backticks
/// and the next run of the same length.
fn code_spans(line: &str) -> Vec<&str> {
    span_ranges(line)
        .into_iter()
        .map(|(start, end)| &line[start..end])
        .collect()
}

/// The byte ranges of the code spans of `line`, without their backticks.
pub(super) fn span_ranges(line: &str) -> Vec<(usize, usize)> {
    let bytes = line.as_bytes();
    let mut spans = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] != b'`' {
            at += 1;
            continue;
        }
        let ticks = bytes[at..].iter().take_while(|&&byte| byte == b'`').count();
        let open = at + ticks;
        let mut close = open;
        let mut found = None;
        while close < bytes.len() {
            if bytes[close] == b'`' {
                let run = bytes[close..]
                    .iter()
                    .take_while(|&&byte| byte == b'`')
                    .count();
                if run == ticks {
                    found = Some(close);
                    break;
                }
                close += run;
            } else {
                close += 1;
            }
        }
        match found {
            Some(close) => {
                spans.push((open, close));
                at = close + ticks;
            }
            None => at = open,
        }
    }
    spans
}

/// `line` with each code span, its backticks included, blanked.
pub(super) fn outside_spans(line: &str) -> String {
    let mut prose = String::with_capacity(line.len());
    let mut at = 0;
    for (start, end) in span_ranges(line) {
        let ticks = line[..start].len() - line[..start].trim_end_matches('`').len();
        prose.push_str(&line[at..start - ticks]);
        prose.push(' ');
        at = end + ticks;
    }
    prose.push_str(&line[at..]);
    prose
}

/// The merge-conflict markers of one file's bytes.
pub(super) fn merge_markers(file: &str, bytes: &[u8]) -> Vec<Hit> {
    let marker = |line: &[u8], mark: u8| {
        line.len() >= 7
            && line[..7].iter().all(|&byte| byte == mark)
            && matches!(line.get(7), None | Some(b' '))
    };
    let mut sides = Vec::new();
    let mut middles = Vec::new();
    for (index, line) in bytes.split(|&byte| byte == b'\n').enumerate() {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if marker(line, b'<') || marker(line, b'>') || marker(line, b'|') {
            sides.push(index + 1);
        } else if line.len() == 7 && line.iter().all(|&byte| byte == b'=') {
            middles.push(index + 1);
        }
    }
    if sides.is_empty() {
        return Vec::new();
    }
    sides
        .into_iter()
        .chain(middles)
        .map(|line| Hit {
            file: file.to_owned(),
            line,
            pattern: Pattern::MergeMarker,
            detail: "a line a conflicted merge or rebase left".to_owned(),
        })
        .collect()
}
