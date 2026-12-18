//! `cargo xtask selfcheck`: the builder's self-check, run over a branch's
//! change before it is handed back (`books/dev/src/how-to/setup.md`). It
//! finds the patterns the rules name that no Clippy lint catches, and ends
//! with the builder's checklist ([`CHECKLIST`]): the faults no pattern can
//! find, which the builder answers in its report's evidence.
//!
//! The change is `cargo xtask check`'s: every file that differs from the
//! merge base with `origin/main` (or with the commit `--base` names),
//! committed, staged or not, and every untracked file git does not ignore
//! (`xtask/src/check.rs`). Of a tracked file only the lines added since
//! that merge base are read, as `git diff` gives them; of an untracked file
//! every line. Merge-conflict markers alone are looked for in every tracked
//! file of the repository, and in the change's untracked files (Claude,
//! 2026-12-07).
//!
//! Each hit is printed as `path:line: pattern (exact|prompt): detail`. An
//! exact hit is a pattern matched by its definition and fails the command;
//! a prompt is a candidate only a reader can judge, which the builder fixes
//! or answers in the report, and which never fails it (Claude, 2026-12-07).
//! The checklist is printed after the hits and the count on every run, and
//! never fails the command either.
//!
//! The exact patterns:
//!
//! - A merge-conflict marker: in any tracked file, a line starting with
//!   seven of `<`, `>` or `|` followed by a space or the line's end, and a
//!   line of exactly seven `=` in a file that holds one of those.
//! - A catch-all error arm: `Err(_)`, `Err(..)` or `Err(_name)` in Rust
//!   code, outside comments and strings, tests included, unless the arm
//!   has a guard.
//! - A backticked repository path that does not exist, in a Rust comment or
//!   a Markdown line: a span `cargo xtask docs` reads as a path
//!   ([`crate::docs::repository_path`]) naming no tracked file or folder and
//!   no file of the change, unless marked planned as `docs` allows.
//! - A dated amendment note: a date written after `amended`, `updated`,
//!   `revised`, `edited`, `corrected`, `superseded` or `changed` (with an
//!   optional `on`, `in`, colon or bracket between), or after `update`,
//!   `amendment`, `addendum`, `correction` or `note`.
//! - An arrow in prose: `->`, `<-`, `=>`, a Unicode arrow or a box-drawing
//!   character outside code spans and fenced blocks (those of a Rust
//!   file's comments too), in a Rust comment or a Markdown line.
//!
//! Only Rust and Markdown files, and `snapshot.txt`, are read for the
//! patterns of the added lines; another file's comments are not. A moved
//! line is an added line, so moving a file asks its mover to fix what the
//! patterns find in it.
//!
//! The prompts:
//!
//! - A default that may stand for a missing value: `unwrap_or`,
//!   `unwrap_or_default`, `unwrap_or_else`, `map_or` and `map_or_else` in
//!   Rust code outside tests. Whether the value came from another process
//!   is the builder's answer.
//! - Expected speech found in no NVDA capture: a `say` or `cut` line added
//!   to a scenario's `snapshot.txt`, and each literal text of at least
//!   three characters in a string on an added line of a `speech().expect(`
//!   call, to its closing bracket, in an end-to-end scenario
//!   (`crates/verbatim-e2e/src/scenarios/`),
//!   looked for as written in every `nvda.txt` and every file under
//!   `experiments/`. Speech built from values or by helpers, and the
//!   message identifiers the rewrite's Core tests assert, are not read.
//! - A backticked symbol that exists nowhere: a span shaped as a Rust path,
//!   a snake-case or camel-case name, a call or a dotted name, whose last
//!   part is no identifier of any tracked Rust or Python file, nor of
//!   NVDA's source when the `nvda` submodule is checked out. A design of
//!   work not yet built, under `docs/design/`, names what it plans, so its
//!   symbols are not read.
//! - A figure in no test or `experiments/` file: a number with a unit of
//!   time, size, share or instructions, in a Markdown line or a Rust
//!   comment outside tests, whose number (or its value in the next larger
//!   or smaller unit) is no number literal of any test code, and which is
//!   not written with its unit in any file under `experiments/`. A match
//!   is no proof that the figure is the one a test pins.
//! - A citation of a crate to be deleted: a name of a crate that the
//!   roadmap's "Replaced and removed" list deletes, read from that list
//!   ([`doomed_crates`]), anywhere in an added line, outside that crate's
//!   own folder and guide, the roadmap and the designs under
//!   `docs/design/`, which say what their builds replace.
//! - A new defect log: a line of Rust code outside tests calling
//!   `defect!`, a helper named for one or `Decision::Defect`, other than an
//!   import.
//!   Whether a plain type could make the path impossible is the builder's
//!   answer.
//! - A bare `return`: the word `return` followed by `;` or `}` in Rust code
//!   outside tests, as in `else { return; }`. Of the two rules the item
//!   offered, this one is exact, where a function's name or its doc saying
//!   it handles input would be a guess; whether the return drops an input
//!   or a failure silently is the builder's answer.
//! - A hand-written `unsafe impl Send` or `unsafe impl Sync`, in any Rust
//!   code, tests included: whether a plain owned type could carry the value
//!   instead is the builder's answer.
//! - An `allow` or `expect` of a lint the workspace denies: a lint set to
//!   `deny` or `forbid` in the root `Cargo.toml`'s `[workspace.lints.*]`
//!   tables, named inside a `#[allow(`, `#![allow(`, `#[expect(` or
//!   `cfg_attr(.., allow(` attribute on an added line, tests included,
//!   whether the attribute is written on one line or several. A
//!   `cfg_attr(test, ..)` attribute is not asked about: it applies only to
//!   the test build, and the build without tests still denies the lint.

mod change;
mod prose;
mod rust;

use std::collections::{BTreeSet, HashSet};
use std::fmt;
use std::fs;
use std::path::Path;
use std::process::ExitCode;
use std::time::Instant;

use crate::check;
use crate::docs;
use crate::waits;

use change::{added_lines, diff_arguments, doomed_crates, merge_markers, read_tracked};
use prose::{Reads, doomed_cited, doomed_detail, doomed_exempt, identifiers, prose_hits};
use rust::{
    LineFacts, Within, comment_prose, denied_lints, lint_attributes, rust_line, snapshot_line,
    speech_calls,
};

/// The builder's checklist, printed at the end of every run: the classes of
/// fault that reached review repeatedly on 2026-12-18 and that no pattern
/// can find. The builder answers each in its report's evidence. This list
/// is the one place they are written; documents link here.
pub const CHECKLIST: &[&str] = &[
    "Every claim a changed document or comment makes is checked against the code it describes.",
    "Each doc comment sits on the item it describes.",
    "Every new handoff between components (a value given to another thread, process or owner) is covered by a test that fails if its line is deleted.",
    "Every field of a pinned or serialized type is named in its pin.",
    "Each test named in a brief or a document can run and pass on the code as it is.",
];

/// The roadmap file holding the list of what the rewrite deletes.
const ROADMAP: &str = "docs/roadmap/skeleton.md";

/// The heading of that list.
const REMOVED_HEADING: &str = "### Replaced and removed";

/// The folder of the end-to-end scenarios whose expectations are read.
const E2E_SCENARIOS: &str = "crates/verbatim-e2e/src/scenarios/";

/// The file of a scenario holding NVDA's speech.
const NVDA_SPEECH: &str = "nvda.txt";

/// The file of a scenario holding Verbatim's expected speech.
const SNAPSHOT: &str = "snapshot.txt";

/// The folder of the designs of work not yet built, whose documents name
/// the symbols they plan and the code their builds replace.
const DESIGNS: &str = "docs/design/";

/// The folder holding experiments' evidence.
const EXPERIMENTS: &str = "experiments/";

/// The words after which a date makes an amendment note.
const AMENDED: &[&str] = &[
    "amended",
    "updated",
    "revised",
    "edited",
    "corrected",
    "superseded",
    "changed",
    "update",
    "amendment",
    "addendum",
    "correction",
    "note",
];

/// The arrows written with two characters.
const ASCII_ARROWS: &[&str] = &["->", "<-", "=>"];

/// The workspace's manifest, whose lint tables name the denied lints.
const MANIFEST: &str = "Cargo.toml";

/// Core's decision that is a defect, which its shell logs as one.
const DEFECT_DECISION: &str = "Decision::Defect(";

/// The name of the call that logs a defect, `defect!(`, and the start of
/// the name of a helper that does, such as a reader's `defect(` or
/// `defect_holding(`.
const DEFECT_HELPER: &str = "defect";

/// The calls that may give a default for a missing value.
const DEFAULTS: &[&str] = &[
    ".unwrap_or(",
    ".unwrap_or_default(",
    ".unwrap_or_else(",
    ".map_or(",
    ".map_or_else(",
];

/// The units a figure is written with, each with its scale within its
/// kind, so a figure is also found in the next larger or smaller unit.
const UNITS: &[&str] = &[
    "ns",
    "µs",
    "us",
    "ms",
    "s",
    "nanoseconds",
    "microseconds",
    "milliseconds",
    "millisecond",
    "seconds",
    "second",
    "%",
    "per cent",
    "percent",
    "bytes",
    "KB",
    "KiB",
    "MB",
    "MiB",
    "GB",
    "GiB",
    "instructions",
];

/// File extensions, so a dotted span naming a file is not read as a symbol.
const EXTENSIONS: &[&str] = &[
    "rs", "md", "toml", "txt", "py", "json", "jsonl", "exe", "dll", "ps1", "sh", "yml", "yaml",
    "scenario", "ftl", "wav", "idl", "h", "c", "cpp", "lock", "xml", "html", "js", "csv", "log",
];

/// A pattern the self-check finds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Pattern {
    MergeMarker,
    CatchAllErrorArm,
    MissingPath,
    DatedAmendment,
    Arrow,
    Default,
    UncapturedSpeech,
    UnknownSymbol,
    UntestedFigure,
    DoomedCrate,
    DefectLog,
    BareReturn,
    UnsafeSendSync,
    AllowedDeniedLint,
}

impl Pattern {
    /// Whether a hit is matched by the pattern's definition and fails the
    /// command, rather than a prompt to answer.
    fn exact(self) -> bool {
        matches!(
            self,
            Self::MergeMarker
                | Self::CatchAllErrorArm
                | Self::MissingPath
                | Self::DatedAmendment
                | Self::Arrow
        )
    }

    fn name(self) -> &'static str {
        match self {
            Self::MergeMarker => "merge-conflict marker",
            Self::CatchAllErrorArm => "catch-all error arm",
            Self::MissingPath => "backticked path that does not exist",
            Self::DatedAmendment => "dated amendment note",
            Self::Arrow => "arrow in prose",
            Self::Default => "default that may stand for a missing value",
            Self::UncapturedSpeech => "expected speech found in no NVDA capture",
            Self::UnknownSymbol => "backticked symbol found nowhere",
            Self::UntestedFigure => "figure in no test or experiments file",
            Self::DoomedCrate => "citation of a crate to be deleted",
            Self::DefectLog => "new defect log",
            Self::BareReturn => "early return with no value",
            Self::UnsafeSendSync => "hand-written unsafe impl of Send or Sync",
            Self::AllowedDeniedLint => "allow or expect of a denied lint",
        }
    }
}

/// One hit: where, which pattern, and what matched.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Hit {
    file: String,
    line: usize,
    pattern: Pattern,
    detail: String,
}

impl fmt::Display for Hit {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = if self.pattern.exact() {
            "exact"
        } else {
            "prompt"
        };
        write!(
            formatter,
            "{}:{}: {} ({kind}): {}",
            self.file,
            self.line,
            self.pattern.name(),
            self.detail
        )
    }
}

/// What the patterns are judged against, read once from the repository.
#[derive(Default)]
struct Corpus {
    /// Every tracked file, and every file of the change that exists.
    files: BTreeSet<String>,
    /// Every identifier of the tracked Rust and Python files, and of
    /// NVDA's source when it is checked out.
    identifiers: HashSet<String>,
    /// The text of every `nvda.txt` and every file under `experiments/`.
    captures: String,
    /// The text of every file under `experiments/`.
    experiments: String,
    /// Every number literal of test code, in its canonical form.
    test_numbers: HashSet<String>,
    /// The crates the roadmap deletes.
    doomed: Vec<String>,
    /// The lints the workspace denies, a Clippy lint as `clippy::name`.
    denied: Vec<String>,
}

impl Corpus {
    /// Whether `path`, from the root, names a file or a folder holding one.
    fn exists(&self, path: &str) -> bool {
        let path = path.trim_end_matches('/');
        if self.files.contains(path) {
            return true;
        }
        let folder = format!("{path}/");
        self.files
            .range(folder.clone()..)
            .next()
            .is_some_and(|file| file.starts_with(&folder))
    }
}

/// Runs the self-check: `cargo xtask selfcheck [--base <commit>]`.
pub fn run(rest: &[String]) -> ExitCode {
    let Some(base) = check::base_argument(rest) else {
        eprintln!("usage: cargo xtask selfcheck [--base <commit>]");
        return ExitCode::from(2);
    };
    let started = Instant::now();
    let root = crate::workspace_root();
    let hits = match hits(root, base) {
        Ok(hits) => hits,
        Err(error) => {
            eprintln!("xtask selfcheck: {error}");
            return ExitCode::FAILURE;
        }
    };
    let exact = hits.iter().filter(|hit| hit.pattern.exact()).count();
    print!("{}", output(&hits, started.elapsed().as_secs_f64()));
    if exact == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// What a run prints: each hit, the count of exact hits and prompts with
/// the run's `seconds`, and then the builder's checklist.
fn output(hits: &[Hit], seconds: f64) -> String {
    use fmt::Write as _;
    let exact = hits.iter().filter(|hit| hit.pattern.exact()).count();
    let mut text = String::new();
    for hit in hits {
        let _ = writeln!(text, "{hit}");
    }
    let _ = writeln!(
        text,
        "xtask selfcheck: {exact} exact hits, which fail it, and {} prompts, each a candidate to fix or answer in the report rather than a verdict; took {seconds:.1} s",
        hits.len() - exact,
    );
    let _ = writeln!(
        text,
        "The builder's checklist, which no pattern can find: answer each in the report's evidence."
    );
    for item in CHECKLIST {
        let _ = writeln!(text, "- {item}");
    }
    text
}

/// Every hit of the change since HEAD's merge base with `base`, and every
/// merge-conflict marker of the tracked files, sorted.
fn hits(root: &Path, base: &str) -> Result<Vec<Hit>, String> {
    let merge_base = check::merge_base(root, base)?;
    let changed = check::changed_since(root, &merge_base)?;
    let diff = check::git(root, &diff_arguments(&merge_base))?;
    let added = added_lines(&diff);
    let tracked = check::git(root, &["ls-files", "-z"])?;
    let tracked: Vec<&str> = tracked.split('\0').filter(|f| !f.is_empty()).collect();

    let mut corpus = Corpus::default();
    let mut hits = read_tracked(root, &tracked, &mut corpus)?;
    let roadmap =
        fs::read_to_string(root.join(ROADMAP)).map_err(|error| format!("{ROADMAP}: {error}"))?;
    corpus.doomed = doomed_crates(&roadmap)?;
    let manifest =
        fs::read_to_string(root.join(MANIFEST)).map_err(|error| format!("{MANIFEST}: {error}"))?;
    corpus.denied = denied_lints(&manifest)?;

    let tracked: HashSet<&str> = tracked.into_iter().collect();
    let mut texts = Vec::new();
    for file in &changed {
        let path = root.join(file);
        if !path.is_file() {
            continue;
        }
        corpus.files.insert(file.clone());
        let Ok(text) = fs::read_to_string(&path) else {
            println!(
                "xtask selfcheck: {file} is not UTF-8 text, so only its merge markers are read"
            );
            continue;
        };
        if is_source(file) {
            corpus.identifiers.extend(identifiers(&text));
        }
        if !tracked.contains(file.as_str()) {
            hits.extend(merge_markers(file, text.as_bytes()));
        }
        texts.push((file, text));
    }
    for (file, text) in texts {
        let lines: Option<&BTreeSet<usize>> = added.get(file.as_str());
        let is_added = |line: usize| {
            if tracked.contains(file.as_str()) {
                lines.is_some_and(|lines| lines.contains(&line))
            } else {
                true
            }
        };
        hits.extend(file_hits(file, &text, &is_added, &corpus));
    }
    hits.sort();
    hits.dedup();
    Ok(hits)
}

/// Whether `file` is a Rust or Python source, whose identifiers a symbol
/// may name.
fn is_source(file: &str) -> bool {
    Path::new(file)
        .extension()
        .is_some_and(|extension| extension == "rs" || extension == "py")
}

/// What judges one line of a file, by its index: the patterns found, each
/// with what matched.
type Judge<'a> = dyn Fn(usize, &str) -> Vec<(Pattern, String)> + 'a;

/// The hits of the added lines of one changed file.
fn file_hits(
    file: &str,
    text: &str,
    is_added: &dyn Fn(usize) -> bool,
    corpus: &Corpus,
) -> Vec<Hit> {
    let path = Path::new(file);
    let extension = path.extension().and_then(|extension| extension.to_str());
    let cites_doomed = !doomed_exempt(file, &corpus.doomed);
    let whole_test = waits::is_test_file(path);
    let (lines, judge): (String, Box<Judge<'_>>) = match extension {
        Some("rs") => {
            let test_lines = waits::cfg_test_lines(text);
            let prose = comment_prose(text);
            let lint_attributes = lint_attributes(text);
            let speech = if file.starts_with(E2E_SCENARIOS) {
                speech_calls(text)
            } else {
                Vec::new()
            };
            (
                text.to_owned(),
                Box::new(move |index, raw| {
                    let facts = LineFacts {
                        in_test: whole_test || test_lines.get(index).copied().unwrap_or(true),
                        within: if speech.get(index).copied().unwrap_or(false) {
                            Within::SpeechCall
                        } else if lint_attributes.get(index).copied().unwrap_or(false) {
                            Within::LintAttribute
                        } else {
                            Within::Code
                        },
                        prose: prose.get(index).copied().unwrap_or(false),
                    };
                    rust_line(raw, facts, cites_doomed, corpus)
                }),
            )
        }
        Some("md") => {
            let reads = Reads {
                paths: !file.starts_with(EXPERIMENTS) && !file.starts_with(docs::UNCHECKED_PATHS),
                symbols: !file.starts_with(DESIGNS),
                figures: true,
            };
            (
                docs::without_fences(text),
                Box::new(move |_, line| {
                    let mut found = prose_hits(line, reads, corpus);
                    if cites_doomed {
                        found.extend(
                            doomed_cited(line, &corpus.doomed)
                                .into_iter()
                                .map(|name| (Pattern::DoomedCrate, doomed_detail(name))),
                        );
                    }
                    found
                }),
            )
        }
        _ if path.file_name().is_some_and(|name| name == SNAPSHOT) => (
            text.to_owned(),
            Box::new(|_, line| snapshot_line(line, corpus)),
        ),
        _ => return Vec::new(),
    };
    let mut hits = Vec::new();
    for (index, line_text) in lines.lines().enumerate() {
        let line = index + 1;
        if is_added(line) {
            hits.extend(
                judge(index, line_text)
                    .into_iter()
                    .map(|(pattern, detail)| Hit {
                        file: file.to_owned(),
                        line,
                        pattern,
                        detail,
                    }),
            );
        }
    }
    hits
}

#[cfg(test)]
mod tests;
