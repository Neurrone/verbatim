//! The `cargo xtask ci` count of the port markers (`docs/porting/markers.md`,
//! "Markers"), on every host: it reports how many `TODO(port)` and
//! `PERF(port)` markers each crate under `crates/` holds, the total on its
//! step's line and each crate's in its log, and fails on a malformed one.
//!
//! A marker is `TODO(port): ` or `PERF(port): ` followed by its reason,
//! opening a line comment (`// `, `/// ` or `//! `). A mention of a marker in
//! backticks, as a comment naming another's marker writes it, is not one,
//! however much of the marker the backticks hold.
//! Anything else that reads as a marker, whatever its case or spacing, is
//! malformed: a reader or a count would miss it. The count may rise, since a
//! porter flags rather than guesses; the guide sets no ceiling.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

/// The two kinds of marker, as they are written.
const KINDS: [&str; 2] = ["TODO(port)", "PERF(port)"];

/// The comment openers a marker may follow.
const OPENERS: [&str; 3] = ["// ", "/// ", "//! "];

/// What one line holds.
#[derive(Debug, PartialEq, Eq)]
enum Found {
    /// A marker of the kind at this index of [`KINDS`].
    Marker(usize),
    /// Something that reads as a marker but is not written as one, and why.
    Malformed(&'static str),
}

/// Runs the count over the crates under `root`: returns the count per
/// crate, its total last ([`report`]), or each malformed marker as the
/// error, one line each, followed by the count.
pub fn check(root: &Path) -> Result<String, String> {
    let mut files = Vec::new();
    crate::waits::collect_crate_files(root, &mut files)?;
    files.sort();
    let mut counts: BTreeMap<String, [usize; 2]> = BTreeMap::new();
    let mut malformed = String::new();
    for file in files {
        let source =
            fs::read_to_string(&file).map_err(|error| format!("{}: {error}", file.display()))?;
        let relative = file.strip_prefix(root).unwrap_or(&file);
        // The crate is the folder under one of the crate folders.
        let crate_name = relative
            .components()
            .nth(1)
            .map_or_default(|first| first.as_os_str().to_string_lossy().into_owned());
        for (index, line) in source.lines().enumerate() {
            for found in scan(line) {
                match found {
                    Found::Marker(kind) => counts.entry(crate_name.clone()).or_default()[kind] += 1,
                    Found::Malformed(why) => {
                        let _ = writeln!(
                            malformed,
                            "{}:{}: malformed port marker: {why} (docs/porting/markers.md)",
                            relative.display().to_string().replace('\\', "/"),
                            index + 1
                        );
                    }
                }
            }
        }
    }
    let count = report(&counts);
    if malformed.is_empty() {
        Ok(count)
    } else {
        Err(format!("{malformed}{count}"))
    }
}

/// The printed count: one line per crate with a marker, then the total.
fn report(counts: &BTreeMap<String, [usize; 2]>) -> String {
    let mut text = String::new();
    let mut total = [0; 2];
    for (name, [todo, perf]) in counts {
        let _ = writeln!(text, "  {name}: {todo} TODO(port), {perf} PERF(port)");
        total[0] += todo;
        total[1] += perf;
    }
    let _ = writeln!(
        text,
        "  total: {} TODO(port), {} PERF(port)",
        total[0], total[1]
    );
    text
}

/// Each marker, or near miss, on `line`.
fn scan(line: &str) -> Vec<Found> {
    let lower = line.to_ascii_lowercase();
    let mut found = Vec::new();
    for (open, _) in lower.match_indices('(') {
        let Some((start, word)) = word_before(&lower, open) else {
            continue;
        };
        let Some(end) = port_after(&lower, open) else {
            continue;
        };
        let written = &line[start..end];
        let before = &line[..start];
        let after = &line[end..];
        // Inside a code span: an odd number of backticks before it.
        if before.matches('`').count() % 2 == 1 {
            continue;
        }
        let kind = KINDS.iter().position(|kind| *kind == written);
        found.push(match kind {
            None => Found::Malformed(if word == "todo" {
                "not written `TODO(port)`"
            } else {
                "not written `PERF(port)`"
            }),
            Some(_) if !OPENERS.iter().any(|opener| before.ends_with(opener)) => {
                Found::Malformed("does not open a line comment")
            }
            Some(kind) => match after.strip_prefix(": ") {
                Some(reason) if !reason.trim().is_empty() => Found::Marker(kind),
                _ => Found::Malformed("gives no reason after `: `"),
            },
        });
    }
    found
}

/// Where `todo` or `perf` starts before the `(` at `open`, spaces between
/// allowed, as a whole word; and which word it is.
fn word_before(lower: &str, open: usize) -> Option<(usize, &'static str)> {
    let head = lower[..open].trim_end();
    ["todo", "perf"].into_iter().find_map(|word| {
        let start = head.strip_suffix(word).map(str::len)?;
        let whole = !head[..start]
            .chars()
            .next_back()
            .is_some_and(|before| before.is_ascii_alphanumeric() || before == '_');
        whole.then_some((start, word))
    })
}

/// Where `port)` ends after the `(` at `open`, spaces inside allowed.
fn port_after(lower: &str, open: usize) -> Option<usize> {
    let rest = &lower[open + 1..];
    let inner = rest.trim_start();
    let after_word = inner.strip_prefix("port")?.trim_start();
    let close = after_word.strip_prefix(')')?;
    Some(lower.len() - close.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_marker_opening_a_comment_with_a_reason_is_counted_by_kind() {
        assert_eq!(
            scan("    // TODO(port): the setting, once it exists."),
            [Found::Marker(0)]
        );
        assert_eq!(
            scan("/// PERF(port): a cache left plain; measure"),
            [Found::Marker(1)]
        );
        assert_eq!(scan("let a = 1; //! TODO(port): why"), [Found::Marker(0)]);
    }

    #[test]
    fn a_mention_in_backticks_is_not_a_marker() {
        assert_eq!(scan("/// owed until it speaks (its `TODO(port)`),"), []);
        assert_eq!(
            scan("//! a porter writes `TODO(port): needs a step` and goes on"),
            []
        );
        assert_eq!(scan("// `a` then `todo (port) spaced`"), []);
        assert_eq!(scan("// a todo (and a port) are words"), []);
        assert_eq!(scan("fn autodo(port) {}"), []);
    }

    #[test]
    fn each_near_miss_is_malformed() {
        let not_todo = [Found::Malformed("not written `TODO(port)`")];
        assert_eq!(scan("// TODO (port): spaced"), not_todo);
        assert_eq!(scan("// todo(Port): cased"), not_todo);
        assert_eq!(scan("// TODO( port ): padded"), not_todo);
        assert_eq!(
            scan("// Perf(port): cased"),
            [Found::Malformed("not written `PERF(port)`")]
        );
        assert_eq!(
            scan("// TODO(port) no colon"),
            [Found::Malformed("gives no reason after `: `")]
        );
        assert_eq!(
            scan("// TODO(port):   "),
            [Found::Malformed("gives no reason after `: `")]
        );
        assert_eq!(
            scan("/* TODO(port): in a block */"),
            [Found::Malformed("does not open a line comment")]
        );
        assert_eq!(
            scan("// see TODO(port): later"),
            [Found::Malformed("does not open a line comment")]
        );
    }

    #[test]
    fn the_report_names_each_crate_and_the_total() {
        let counts = BTreeMap::from([
            ("verbatim-a".to_owned(), [2, 1]),
            ("verbatim-b".to_owned(), [3, 0]),
        ]);
        assert_eq!(
            report(&counts),
            "  verbatim-a: 2 TODO(port), 1 PERF(port)\n  verbatim-b: 3 TODO(port), 0 PERF(port)\n  total: 5 TODO(port), 1 PERF(port)\n"
        );
    }

    #[test]
    fn a_malformed_marker_fails_the_check_naming_its_line() {
        let root = verbatim_test_temp::TempFolder::new("xtask-markers-malformed");
        let source = root.join("crates").join("verbatim-a").join("src");
        fs::create_dir_all(&source).unwrap();
        fs::create_dir_all(root.join("old")).unwrap();
        fs::write(
            source.join("lib.rs"),
            "// TODO(port): a reason.\n// `TODO(port): a mention`\nfn a() {} // TODO (port): spaced\n",
        )
        .unwrap();
        assert_eq!(
            check(&root),
            Err("crates/verbatim-a/src/lib.rs:3: malformed port marker: not written `TODO(port)` (docs/porting/markers.md)\n  verbatim-a: 1 TODO(port), 0 PERF(port)\n  total: 1 TODO(port), 0 PERF(port)\n".to_owned())
        );
    }
}
