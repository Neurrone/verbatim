//! `cargo xtask selfcheck`: the builder's self-check, run over a branch's
//! change before it is handed back (`docs/roadmap/skeleton.md`, "The
//! builder's self-check"). It finds the patterns the rules name that no
//! Clippy lint catches.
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
//! - A new defect log: a line of Rust code outside tests naming the defect
//!   target, `DEFECT_TARGET` or `"verbatim::defect"`, other than an import.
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

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt;
use std::fs;
use std::path::Path;
use std::process::ExitCode;
use std::time::Instant;

use crate::check;
use crate::docs;
use crate::waits;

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

/// What a line that logs a defect names: the defect target, Core's
/// `Decision::Defect`, or a reader's or outpost's `defect(` helper.
const DEFECT_TARGETS: &[&str] = &["DEFECT_TARGET", "\"verbatim::defect\"", "Decision::Defect("];

/// The start of the name of a helper that logs a defect, such as a
/// reader's `defect(` or `defect_holding(`.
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
    for hit in &hits {
        println!("{hit}");
    }
    println!(
        "xtask selfcheck: {exact} exact hits, which fail it, and {} prompts, each a candidate to fix or answer in the report rather than a verdict; took {:.1} s",
        hits.len() - exact,
        started.elapsed().as_secs_f64()
    );
    if exact == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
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

/// Reads every file of `tracked` into `corpus`, and NVDA's source's
/// identifiers when it is checked out, returning the merge-conflict
/// markers found.
fn read_tracked(root: &Path, tracked: &[&str], corpus: &mut Corpus) -> Result<Vec<Hit>, String> {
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
fn diff_arguments(base: &str) -> [&str; 11] {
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
fn added_lines(diff: &str) -> BTreeMap<String, BTreeSet<usize>> {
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
fn doomed_crates(roadmap: &str) -> Result<Vec<String>, String> {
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
    if crates.is_empty() {
        return Err(format!(
            "{ROADMAP}'s {REMOVED_HEADING:?} names no crate it deletes, so its form has changed"
        ));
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
fn span_ranges(line: &str) -> Vec<(usize, usize)> {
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
fn outside_spans(line: &str) -> String {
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
fn merge_markers(file: &str, bytes: &[u8]) -> Vec<Hit> {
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

/// What a line of Rust is, for [`rust_line`].
#[derive(Clone, Copy)]
struct LineFacts {
    /// It is test code.
    in_test: bool,
    /// What it is part of.
    within: Within,
    /// Its comment is prose, outside a fenced code block of the comments.
    prose: bool,
}

/// What a line of Rust is part of, for [`rust_line`].
#[derive(Clone, Copy, PartialEq, Eq)]
enum Within {
    /// Code of no construct the patterns read apart.
    Code,
    /// An end-to-end scenario's `speech().expect(` call.
    SpeechCall,
    /// An attribute that allows or expects lints.
    LintAttribute,
}

/// For each line of Rust `text`, whether it is part of an attribute that
/// allows or expects lints: an attribute, from the line whose code starts
/// with `#[` or `#![` to the bracket that closes it, that holds `allow(` or
/// `expect(` on any of its lines. An attribute whose predicate is exactly
/// `test`, `cfg_attr(test, ..)`, is not one: it applies only to the test
/// build, and the build without tests still denies the lint for every line
/// of code outside the tests.
fn lint_attributes(text: &str) -> Vec<bool> {
    let mut marks = Vec::new();
    let mut open: Option<(usize, String)> = None;
    let mut depth = 0_i64;
    for raw in text.lines() {
        let bare = waits::strip_strings(&waits::strip_comments(raw));
        let trimmed = bare.trim_start();
        marks.push(false);
        if open.is_none() && (trimmed.starts_with("#[") || trimmed.starts_with("#![")) {
            open = Some((marks.len() - 1, String::new()));
            depth = 0;
        }
        let Some((first, attribute)) = open.as_mut() else {
            continue;
        };
        attribute.push_str(&bare);
        for character in bare.chars() {
            match character {
                '(' | '[' => depth += 1,
                ')' | ']' => depth -= 1,
                _ => {}
            }
        }
        if depth > 0 {
            continue;
        }
        let compact: String = attribute
            .chars()
            .filter(|character| !character.is_whitespace())
            .collect();
        let allows = compact.contains("allow(") || compact.contains("expect(");
        let test_only =
            compact.starts_with("#![cfg_attr(test,") || compact.starts_with("#[cfg_attr(test,");
        if allows && !test_only {
            for mark in &mut marks[*first..] {
                *mark = true;
            }
        }
        open = None;
    }
    marks
}

/// The lints the root manifest's `[workspace.lints.<tool>]` tables set to
/// `deny` or `forbid`, a Clippy lint as `clippy::name` and a compiler lint
/// by its name.
fn denied_lints(manifest: &str) -> Result<Vec<String>, String> {
    let mut denied = Vec::new();
    let mut tool: Option<&str> = None;
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            tool = line
                .strip_prefix("[workspace.lints.")
                .and_then(|rest| rest.strip_suffix(']'));
            continue;
        }
        let Some(tool) = tool else { continue };
        let Some((name, level)) = line.split_once('=') else {
            continue;
        };
        if line.starts_with('#') {
            continue;
        }
        let level = level.trim();
        if ["\"deny\"", "\"forbid\""]
            .iter()
            .any(|word| level == *word || level.contains(&format!("level = {word}")))
        {
            let name = name.trim();
            denied.push(if tool == "rust" {
                name.to_owned()
            } else {
                format!("{tool}::{name}")
            });
        }
    }
    if denied.is_empty() {
        return Err(format!(
            "{MANIFEST} denies no lint in a `[workspace.lints.<tool>]` table, so its form has changed"
        ));
    }
    Ok(denied)
}

/// The denied lints of `denied` that `code` names as a whole name.
fn names_lints<'a>(code: &str, denied: &'a [String]) -> Vec<&'a str> {
    let is_name =
        |character: char| character.is_alphanumeric() || character == '_' || character == ':';
    denied
        .iter()
        .filter(|lint| {
            code.match_indices(lint.as_str()).any(|(at, _)| {
                !code[..at].chars().next_back().is_some_and(is_name)
                    && !code[at + lint.len()..].chars().next().is_some_and(is_name)
            })
        })
        .map(String::as_str)
        .collect()
}

/// Whether `code`, stripped of comments and strings, calls or defines a
/// function whose name starts with `defect`, such as `defect(` or
/// `defect_holding(`: the name is not the end of a longer one, and an
/// opening bracket follows it.
fn calls_defect(code: &str) -> bool {
    let in_name = |character: char| character.is_alphanumeric() || character == '_';
    code.match_indices(DEFECT_HELPER).any(|(at, _)| {
        let rest = &code[at..];
        !code[..at].chars().next_back().is_some_and(in_name)
            && rest.trim_start_matches(in_name).starts_with('(')
    })
}

/// Whether `code`, stripped of comments, holds a bare `return`: the word
/// followed by `;` or `}`.
fn bare_return(code: &str) -> bool {
    code.match_indices("return").any(|(at, word)| {
        let before = code[..at].chars().next_back();
        let after = code[at + word.len()..].trim_start().chars().next();
        !before.is_some_and(|character| character.is_alphanumeric() || character == '_')
            && matches!(after, Some(';' | '}'))
    })
}

/// The trait of a hand-written `unsafe impl` of `Send` or `Sync` in `code`.
fn unsafe_send_sync(code: &str) -> Option<&'static str> {
    let (_, rest) = code.split_once("unsafe impl")?;
    let (header, _) = rest.split_once(" for ")?;
    let name = header
        .trim()
        .rsplit(|character: char| !(character.is_alphanumeric() || character == '_'))
        .next()?;
    ["Send", "Sync"].into_iter().find(|marker| *marker == name)
}

/// For each line of Rust `text`, whether its comment is prose: it has a
/// comment, and the comment is not in, or a fence of, a fenced code block,
/// read as [`docs::without_fences`] reads Markdown.
fn comment_prose(text: &str) -> Vec<bool> {
    let comments: Vec<&str> = text
        .lines()
        .map(|raw| {
            let code = waits::strip_comments(raw);
            raw[code.len()..].trim_start_matches(['/', '!'])
        })
        .collect();
    let unfenced = docs::without_fences(&comments.join("\n"));
    let unfenced: Vec<&str> = unfenced.lines().collect();
    comments
        .iter()
        .enumerate()
        .map(|(index, comment)| {
            !comment.trim().is_empty() && unfenced.get(index).is_some_and(|line| line == comment)
        })
        .collect()
}

/// For each line of Rust `text`, whether it is part of a
/// `speech().expect(` call, from that text to the bracket that closes it.
fn speech_calls(text: &str) -> Vec<bool> {
    const CALL: &str = "speech().expect(";
    let mut marks = Vec::new();
    let mut depth = 0_i64;
    for raw in text.lines() {
        let bare = waits::strip_strings(&waits::strip_comments(raw));
        let mut rest = bare.as_str();
        let mut marked = depth > 0;
        if depth == 0
            && let Some(at) = bare.find(CALL)
        {
            rest = &bare[at + CALL.len() - 1..];
            marked = true;
        }
        if marked {
            for character in rest.chars() {
                match character {
                    '(' | '[' => depth += 1,
                    ')' | ']' => depth -= 1,
                    _ => {}
                }
                if depth <= 0 {
                    depth = 0;
                    break;
                }
            }
        }
        marks.push(marked);
    }
    marks
}

/// The hits of one line of Rust, as `facts` describe it, read for
/// citations of the crates to be deleted when `cites_doomed`.
fn rust_line(
    raw: &str,
    facts: LineFacts,
    cites_doomed: bool,
    corpus: &Corpus,
) -> Vec<(Pattern, String)> {
    let in_test = facts.in_test;
    let mut hits = Vec::new();
    let code = waits::strip_comments(raw);
    let comment = raw[code.len()..].trim_start_matches(['/', '!']);
    let bare = waits::strip_strings(&code);
    if let Some(arm) = catch_all_error_arm(&bare) {
        hits.push((Pattern::CatchAllErrorArm, arm));
    }
    if !in_test && let Some(call) = DEFAULTS.iter().find(|call| bare.contains(**call)) {
        hits.push((
            Pattern::Default,
            format!(
                "`{}`: answer whether the value can be missing from another process, the system, a file or the user",
                call.trim_matches(['.', '('])
            ),
        ));
    }
    if cites_doomed {
        for name in doomed_cited(&format!("{bare} {comment}"), &corpus.doomed) {
            hits.push((Pattern::DoomedCrate, doomed_detail(name)));
        }
    }
    let import = bare.trim_start().starts_with("use ") || bare.trim_start().starts_with("pub use ");
    if !in_test
        && !import
        && (DEFECT_TARGETS.iter().any(|target| code.contains(target)) || calls_defect(&bare))
    {
        hits.push((
            Pattern::DefectLog,
            "answer whether a plain type could make this path impossible, so that no log is needed"
                .to_owned(),
        ));
    }
    if !in_test && bare_return(&bare) {
        hits.push((
            Pattern::BareReturn,
            "answer whether it drops an input or a failure silently, rather than passing it up or turning it into an input".to_owned(),
        ));
    }
    if let Some(marker) = unsafe_send_sync(&bare) {
        hits.push((
            Pattern::UnsafeSendSync,
            format!("`unsafe impl {marker}`: answer why no owned type that is already {marker} can carry the value"),
        ));
    }
    if facts.within == Within::LintAttribute {
        for lint in names_lints(&bare, &corpus.denied) {
            hits.push((
                Pattern::AllowedDeniedLint,
                format!("`{lint}` is denied workspace-wide: answer why this code may break it, or fix the code"),
            ));
        }
    }
    if facts.within == Within::SpeechCall {
        for fragment in string_fragments(&code) {
            if !corpus.captures.contains(fragment) {
                hits.push((Pattern::UncapturedSpeech, format!("{fragment:?}")));
            }
        }
    }
    if facts.prose && code.len() < raw.len() {
        let reads = Reads {
            paths: true,
            symbols: true,
            figures: !in_test,
        };
        hits.extend(prose_hits(comment, reads, corpus));
    }
    hits
}

/// The hit of one line of a `snapshot.txt`: a `say` or `cut` line whose
/// speech no capture holds.
fn snapshot_line(line: &str, corpus: &Corpus) -> Vec<(Pattern, String)> {
    line.strip_prefix("say ")
        .or_else(|| line.strip_prefix("cut "))
        .filter(|said| !corpus.captures.contains(*said))
        .map(|said| (Pattern::UncapturedSpeech, format!("{said:?}")))
        .into_iter()
        .collect()
}

/// Which of the patterns that only some prose is read for a line of
/// prose is read for.
#[derive(Clone, Copy)]
struct Reads {
    /// Backticked repository paths.
    paths: bool,
    /// Backticked symbols.
    symbols: bool,
    /// Figures.
    figures: bool,
}

/// The hits of one line of prose, a Markdown line or a Rust comment:
/// paths and symbols in its code spans, and amendments, arrows and figures
/// outside them, each as `reads` says.
fn prose_hits(line: &str, reads: Reads, corpus: &Corpus) -> Vec<(Pattern, String)> {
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
fn catch_all_error_arm(code: &str) -> Option<String> {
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
fn doomed_exempt(file: &str, doomed: &[String]) -> bool {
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
fn doomed_cited<'a>(text: &str, doomed: &'a [String]) -> Vec<&'a str> {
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

fn doomed_detail(name: &str) -> String {
    format!(
        "`{name}`: the roadmap's \"Replaced and removed\" deletes it, so cite Microsoft's documentation, NVDA or the parity entry"
    )
}

/// The literal text of each string on a line of code, cut at format
/// placeholders, each piece of at least three characters with a letter.
fn string_fragments(code: &str) -> Vec<&str> {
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
fn identifiers(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|character: char| !(character.is_ascii_alphanumeric() || character == '_'))
        .filter(|word| {
            word.chars()
                .next()
                .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        })
        .map(str::to_owned)
}

/// Adds the identifiers of every Python file under `folder`.
fn add_python_identifiers(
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
fn test_numbers(path: &Path, text: &str) -> Vec<String> {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A corpus holding `files`, the identifiers `known`, the captures
    /// `captures` and the test numbers `numbers`.
    fn corpus(files: &[&str], known: &[&str], captures: &str, numbers: &[&str]) -> Corpus {
        Corpus {
            files: files.iter().map(|file| (*file).to_owned()).collect(),
            identifiers: known.iter().map(|name| (*name).to_owned()).collect(),
            captures: captures.to_owned(),
            experiments: captures.to_owned(),
            test_numbers: numbers.iter().map(|number| (*number).to_owned()).collect(),
            doomed: vec!["verbatim-gone".to_owned(), "verbatim-gone-logic".to_owned()],
            denied: vec![
                "unsafe_code".to_owned(),
                "clippy::panic".to_owned(),
                "clippy::unwrap_used".to_owned(),
            ],
        }
    }

    /// The patterns of every line of `text`, as a changed file `file`.
    fn patterns(file: &str, text: &str, corpus: &Corpus) -> Vec<(usize, Pattern)> {
        file_hits(file, text, &|_| true, corpus)
            .into_iter()
            .map(|hit| (hit.line, hit.pattern))
            .collect()
    }

    /// Seven of `mark`, written so this file holds no marker itself.
    fn seven(mark: char) -> String {
        std::iter::repeat_n(mark, 7).collect()
    }

    #[test]
    fn a_diff3_conflict_is_found_by_its_base_marker() {
        let conflicted = format!(
            "{} HEAD\nours\n{} parent of 1234567 (a commit)\nbase\n{}\ntheirs\n{} branch\n",
            seven('<'),
            seven('|'),
            seven('='),
            seven('>')
        );
        let lines: Vec<usize> = merge_markers("docs/roadmap.md", conflicted.as_bytes())
            .into_iter()
            .map(|hit| hit.line)
            .collect();
        assert_eq!(lines, [1, 3, 7, 5]);
        // The base marker alone, as a rebase left it on main.
        let base_only = format!("row\n{} parent of 1234567 (a commit)\nrow\n", seven('|'));
        assert_eq!(
            merge_markers("docs/roadmap.md", base_only.as_bytes()).len(),
            1
        );
    }

    #[test]
    fn merge_markers_are_found_in_any_file_and_a_lone_rule_of_equals_signs_is_not() {
        let conflicted = format!(
            "a\n{} HEAD\nours\n{}\ntheirs\n{} branch\n",
            seven('<'),
            seven('='),
            seven('>')
        );
        let lines: Vec<usize> = merge_markers("any.toml", conflicted.as_bytes())
            .into_iter()
            .map(|hit| hit.line)
            .collect();
        assert_eq!(lines, [2, 6, 4]);
        let heading = format!("Title\n{}\n", seven('='));
        assert_eq!(merge_markers("doc.md", heading.as_bytes()), []);
        let crlf = format!("{}\r\n", seven('>'));
        assert_eq!(merge_markers("crlf.txt", crlf.as_bytes()).len(), 1);
    }

    #[test]
    fn a_catch_all_error_arm_is_exact_in_code_and_ignored_in_comments_and_strings() {
        let corpus = corpus(&[], &[], "", &[]);
        let source = "fn f() {\n    match x { Ok(v) => v, Err(_) => 0 }\n    if let Err(..) = y {}\n    let Err(_e) = z else { return };\n    match w { Err(error) => return Err(error) }\n    // Err(_) => in a comment\n    let s = \"Err(_)\";\n    MyErr(_);\n}\n";
        let found = patterns("crates/a/src/lib.rs", source, &corpus);
        let arms: Vec<usize> = found
            .iter()
            .filter(|(_, pattern)| *pattern == Pattern::CatchAllErrorArm)
            .map(|(line, _)| *line)
            .collect();
        assert_eq!(arms, [2, 3, 4]);
        let guarded = "fn f() { match r { Err(_) if gone(h) => {} Err(e) => return Err(e) } }\n";
        assert_eq!(patterns("crates/a/src/lib.rs", guarded, &corpus), []);
        assert!(Pattern::CatchAllErrorArm.exact());
    }

    #[test]
    fn a_default_is_a_prompt_outside_tests_only() {
        let corpus = corpus(&[], &[], "", &[]);
        let source = "fn f() { let p = read.pid().unwrap_or(0); }\n#[cfg(test)]\nmod tests {\n    fn g() { let q = r.unwrap_or_default(); }\n}\n";
        let found = patterns("crates/a/src/lib.rs", source, &corpus);
        assert_eq!(found, [(1, Pattern::Default)]);
        assert!(!Pattern::Default.exact());
    }

    #[test]
    fn a_missing_backticked_path_is_exact_unless_planned_and_a_folder_exists_through_its_files() {
        let corpus = corpus(&["crates/a/src/lib.rs"], &[], "", &[]);
        let document = "See `crates/a/src/lib.rs` and `crates/a`.\nSee `crates/a/src/gone.rs`.\nSee `crates/b` (planned).\n";
        assert_eq!(
            patterns("docs/x.md", document, &corpus),
            [(2, Pattern::MissingPath)]
        );
        let source = "// Read by `crates/a/src/old.rs:12`.\nfn f() {}\n";
        assert_eq!(
            patterns("crates/a/src/lib.rs", source, &corpus),
            [(1, Pattern::MissingPath)]
        );
    }

    #[test]
    fn an_unknown_symbol_is_a_prompt_and_a_known_one_or_a_plain_word_is_not() {
        let corpus = corpus(&[], &["known_function", "Speaker"], "", &[]);
        let document = "Calls `known_function`, `Core::Speaker`, `say` and `lib.rs`.\nCalls `gone_function()`.\nCalls `speech.speakText`.\n";
        assert_eq!(
            patterns("docs/x.md", document, &corpus),
            [(2, Pattern::UnknownSymbol), (3, Pattern::UnknownSymbol)]
        );
        assert_eq!(patterns("docs/design/x.md", document, &corpus), []);
    }

    #[test]
    fn a_dated_amendment_note_is_exact_and_a_decision_stamp_is_not() {
        let corpus = corpus(&[], &[], "", &[]);
        let document = "The model (Dickson, 2026-12-07).\nIts trust model revised on 2026-11-06.\n**Update (2026-12-01):** more.\nAmended: 2026-12-02.\nThe date `updated 2026-12-03` in code.\n";
        assert_eq!(
            patterns("docs/x.md", document, &corpus),
            [
                (2, Pattern::DatedAmendment),
                (3, Pattern::DatedAmendment),
                (4, Pattern::DatedAmendment)
            ]
        );
    }

    #[test]
    fn an_arrow_in_prose_is_exact_and_one_in_code_is_not() {
        let corpus = corpus(&[], &[], "", &[]);
        let document = "Key, then focus, then speech.\nKey -> focus -> speech.\nKey \u{2192} focus.\nThe signature `fn f() -> T`.\n<!-- a comment -->\n```\nfn g() -> T {}\n```\n";
        assert_eq!(
            patterns("docs/x.md", document, &corpus),
            [(2, Pattern::Arrow), (3, Pattern::Arrow)]
        );
        let source = "// queue => reducer\nfn f() -> u8 { 0 }\n";
        assert_eq!(
            patterns("crates/a/src/lib.rs", source, &corpus),
            [(1, Pattern::Arrow)]
        );
        let example = "//! A job:\n//!\n//! ```\n//! async fn job(cx: Cx) -> Result<(), GaveUp> {\n//! }\n//! ```\n//! Then a -> b.\nfn f() {}\n";
        assert_eq!(
            patterns("crates/a/src/lib.rs", example, &corpus),
            [(7, Pattern::Arrow)]
        );
    }

    #[test]
    fn a_figure_is_a_prompt_unless_a_test_or_an_experiment_holds_it() {
        let corpus = corpus(&[], &[], "measured 7.5 ms there", &["220", "10000"]);
        let document = "It takes 0.22 s.\nUnder 10,000 instructions.\nAbout 7.5 ms.\nAbout 41 ms.\nOn 2026-12-07, 3 sections.\n";
        assert_eq!(
            patterns("docs/x.md", document, &corpus),
            [(4, Pattern::UntestedFigure)]
        );
    }

    #[test]
    fn a_citation_of_a_crate_to_be_deleted_is_a_prompt_outside_its_own_files() {
        let corpus = corpus(&["crates/verbatim-gone/src/lib.rs"], &[], "", &[]);
        let document = "As `crates/verbatim-gone` does.\nAs verbatim-gone-logic does.\nAs verbatim-gone-rewrite does.\n";
        assert_eq!(
            patterns("docs/x.md", document, &corpus),
            [(1, Pattern::DoomedCrate), (2, Pattern::DoomedCrate)]
        );
        let source = "use verbatim_gone::Thing;\n";
        assert_eq!(
            patterns("crates/new/src/lib.rs", source, &corpus),
            [(1, Pattern::DoomedCrate)]
        );
        assert_eq!(
            patterns("crates/verbatim-gone/src/lib.rs", source, &corpus),
            []
        );
        assert_eq!(patterns("docs/roadmap/skeleton.md", document, &corpus), []);
        assert_eq!(patterns("docs/design/x.md", document, &corpus), []);
    }

    #[test]
    fn expected_speech_is_a_prompt_unless_a_capture_holds_it() {
        let corpus = corpus(&[], &[], "say alpha 2 of 4\n", &[]);
        let snapshot = "step 1: press downarrow\nsay alpha 2 of 4\nsay gamma 9 of 9\n";
        assert_eq!(
            patterns(
                "crates/c/src/features/f/scenarios/s/snapshot.txt",
                snapshot,
                &corpus
            ),
            [(3, Pattern::UncapturedSpeech)]
        );
        let scenario = "fn s() {\n    scenario.speech().expect(&[\"alpha 2 of 4\"]);\n    scenario.speech().expect(&[&format!(\"{title} window gone\")]);\n    scenario.speech().expect(&[\n        \"zebra on its own line\",\n    ]);\n    keys.send(&[\"tab\"]).expect(\"opens the second text box\");\n}\n";
        assert_eq!(
            patterns("crates/verbatim-e2e/src/scenarios/x.rs", scenario, &corpus),
            [
                (3, Pattern::UncapturedSpeech),
                (5, Pattern::UncapturedSpeech)
            ]
        );
    }

    #[test]
    fn only_added_lines_are_read() {
        let corpus = corpus(&[], &[], "", &[]);
        let document = "a -> b\nc -> d\n";
        let hits = file_hits("docs/x.md", document, &|line| line == 2, &corpus);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].line, 2);
    }

    #[test]
    fn the_added_lines_are_read_from_a_diff_without_context() {
        let diff = "diff --git a/x.md b/x.md\n--- a/x.md\n+++ b/x.md\n@@ -1,0 +2,3 @@\n+a\n+b\n+c\n@@ -9 +12 @@\n-old\n+new\n@@ -20,2 +22,0 @@\n-gone\n-gone\ndiff --git a/y.rs b/y.rs\n--- a/y.rs\n+++ /dev/null\n@@ -1 +0,0 @@\n-x\n";
        let added = added_lines(diff);
        assert_eq!(
            added,
            BTreeMap::from([("x.md".to_owned(), BTreeSet::from([2, 3, 4, 12]))])
        );
        // A removed line reading `-- x` and an added one reading `++ y`
        // are changed lines, not a header.
        let lookalike = "diff --git a/z.md b/z.md\n--- a/z.md\n+++ b/z.md\n@@ -1 +1,2 @@\n--- x\n+++ y\n+z\n@@ -5 +6 @@\n-o\n+n\n";
        assert_eq!(
            added_lines(lookalike),
            BTreeMap::from([("z.md".to_owned(), BTreeSet::from([1, 2, 6]))])
        );
    }

    #[test]
    fn the_crates_to_be_deleted_are_read_from_the_roadmaps_list() {
        let roadmap = "## Phase\n\n### Replaced and removed\n\nIntro.\n\n- [ ] `crates/verbatim-old` (today's): replaced by the new one; deleted in order.\n- [ ] `crates/verbatim-a` and `crates/verbatim-a-logic`: replaced; deleted.\n- [ ] `crates/verbatim-kept`'s part (`crates/verbatim-kept/src/x.rs`): rewritten with the shells.\n- [ ] The registry (`crates/verbatim-e2e/src/registry.rs`): deleted when `crates/verbatim-e2e`'s scenarios move.\n- [ ] `crates/verbatim-ext`: replaced whole by the new design.\n\n### Next\n\n- [ ] `crates/verbatim-later`: deleted.\n";
        assert_eq!(
            doomed_crates(roadmap).expect("the list is there"),
            [
                "verbatim-old",
                "verbatim-a",
                "verbatim-a-logic",
                "verbatim-ext"
            ]
        );
        assert!(doomed_crates("## Nothing here\n").is_err());
    }

    /// The added lines are found whatever prefixes the user's git
    /// configuration gives a diff.
    #[test]
    fn the_added_lines_are_found_with_diff_prefixes_configured_away() {
        let temp = verbatim_test_temp::TempFolder::new("xtask-selfcheck-prefix");
        let root = temp.path();
        let run = |git_args: &[&str]| {
            check::git(root, git_args).unwrap_or_else(|error| panic!("{error}"))
        };
        run(&["init", "--quiet", "--initial-branch=main"]);
        run(&["config", "user.email", "selfcheck@example.invalid"]);
        run(&["config", "user.name", "selfcheck"]);
        run(&["config", "commit.gpgsign", "false"]);
        fs::write(root.join("a.md"), "one\n").expect("write");
        run(&["add", "."]);
        run(&["commit", "--quiet", "-m", "base"]);
        let base = run(&["rev-parse", "HEAD"]);
        fs::write(root.join("a.md"), "one\ntwo -> three\n").expect("write");
        let expected = BTreeMap::from([("a.md".to_owned(), BTreeSet::from([2]))]);
        for (key, value) in [("diff.noprefix", "true"), ("diff.mnemonicPrefix", "true")] {
            run(&["config", key, value]);
            let diff = run(&diff_arguments(base.trim()));
            assert_eq!(added_lines(&diff), expected, "{key}");
            run(&["config", "--unset", key]);
        }
    }

    #[test]
    fn a_defect_log_is_a_prompt_outside_tests_and_imports() {
        let corpus = corpus(&[], &[], "", &[]);
        let source = "use verbatim_model::DEFECT_TARGET;\nfn f() {\n    tracing::error!(target: DEFECT_TARGET, \"Core found a defect\");\n    tracing::warn!(target: \"verbatim::defect\", \"gone\");\n    tracing::warn!(target: \"verbatim::audio\", \"reopened\");\n    // DEFECT_TARGET in a comment\n    self.log(Decision::Defect(Defect::LateReply));\n    return defect(\"the window has no process\");\n    let r = text::defect(span);\n    has_defect(x);\n    let d = Defect::LateReply;\n    defect_holding(unsent, \"a job for an ended worker\");\n    let defects = 2;\n}\n#[cfg(test)]\nmod tests {\n    fn g() { tracing::error!(target: DEFECT_TARGET, \"x\"); }\n}\n";
        assert_eq!(
            patterns("crates/a/src/lib.rs", source, &corpus),
            [
                (3, Pattern::DefectLog),
                (4, Pattern::DefectLog),
                (7, Pattern::DefectLog),
                (8, Pattern::DefectLog),
                (9, Pattern::DefectLog),
                (12, Pattern::DefectLog)
            ]
        );
        assert!(!Pattern::DefectLog.exact());
    }

    #[test]
    fn a_bare_return_is_a_prompt_outside_tests() {
        let corpus = corpus(&[], &[], "", &[]);
        let source = "fn f(x: Option<u8>) {\n    let Some(y) = x else { return; };\n    let Some(z) = x else { return };\n    if y == z {\n        return;\n    }\n    return_to(y);\n    let r = \"return;\";\n}\nfn g() -> u8 {\n    return 1;\n}\n#[cfg(test)]\nmod tests {\n    fn h() { return; }\n}\n";
        assert_eq!(
            patterns("crates/a/src/lib.rs", source, &corpus),
            [
                (2, Pattern::BareReturn),
                (3, Pattern::BareReturn),
                (5, Pattern::BareReturn)
            ]
        );
        assert!(!Pattern::BareReturn.exact());
    }

    #[test]
    fn a_hand_written_unsafe_impl_of_send_or_sync_is_a_prompt() {
        let corpus = corpus(&[], &[], "", &[]);
        let source = "unsafe impl Send for Handle {}\nunsafe impl<T: Copy> Sync for Slot<T> {}\nunsafe impl std::marker::Send for Raw {}\nunsafe impl GlobalAlloc for Arena {}\nimpl Send for Nothing {}\n// unsafe impl Send for Comment {}\n";
        assert_eq!(
            patterns("crates/a/src/lib.rs", source, &corpus),
            [
                (1, Pattern::UnsafeSendSync),
                (2, Pattern::UnsafeSendSync),
                (3, Pattern::UnsafeSendSync)
            ]
        );
        assert!(!Pattern::UnsafeSendSync.exact());
    }

    #[test]
    fn an_allow_or_expect_of_a_denied_lint_is_a_prompt() {
        let corpus = corpus(&[], &[], "", &[]);
        let source = "#![cfg_attr(not(test), allow(clippy::panic, clippy::doc_markdown))]\n#![allow(\n    unsafe_code,\n    clippy::too_many_lines\n)]\n#[expect(clippy::unwrap_used, reason = \"a test's own value\")]\nfn f() {\n    let v = x.expect(\"unsafe_code\");\n    let w = clippy::panic;\n}\n#[allow(clippy::too_many_lines, clippy::panics)]\nfn g() {}\n#![cfg_attr(\n    windows,\n    allow(\n        clippy::panic,\n        clippy::unwrap_used\n    )\n)]\n#![cfg_attr(\n    test,\n    allow(\n        clippy::panic,\n        clippy::unwrap_used\n    )\n)]\n#![cfg_attr(test, allow(clippy::panic))]\n#[derive(Debug)]\nfn h() { let u = clippy::panic; }\n";
        assert_eq!(
            patterns("crates/a/src/lib.rs", source, &corpus),
            [
                (1, Pattern::AllowedDeniedLint),
                (3, Pattern::AllowedDeniedLint),
                (6, Pattern::AllowedDeniedLint),
                (16, Pattern::AllowedDeniedLint),
                (17, Pattern::AllowedDeniedLint)
            ]
        );
        assert!(!Pattern::AllowedDeniedLint.exact());
    }

    #[test]
    fn the_denied_lints_are_read_from_the_workspace_lint_tables() {
        let manifest = "[package]\nname = \"x\"\n\n[workspace.lints.rust]\nmissing_docs = \"warn\"\nunsafe_code = \"deny\"\n# panic = \"deny\"\n\n[workspace.lints.clippy]\npedantic = { level = \"warn\", priority = -1 }\nunwrap_used = \"deny\"\nexit = { level = \"forbid\" }\n\n[profile.dev]\nopt-level = \"deny\"\n";
        assert_eq!(
            denied_lints(manifest).expect("the tables are there"),
            ["unsafe_code", "clippy::unwrap_used", "clippy::exit"]
        );
        assert!(denied_lints("[package]\nname = \"x\"\n").is_err());
        let real =
            fs::read_to_string(crate::workspace_root().join(MANIFEST)).expect("the manifest");
        let denied = denied_lints(&real).expect("the tables are there");
        for lint in [
            "unsafe_code",
            "clippy::wildcard_enum_match_arm",
            "clippy::unwrap_used",
        ] {
            assert!(
                denied.iter().any(|known| known == lint),
                "{lint} in {denied:?}"
            );
        }
    }

    /// The roadmap's own list names the crates its items delete, so the
    /// reading has not drifted from the list's form.
    #[test]
    fn the_roadmaps_list_names_todays_crates_to_be_deleted() {
        let roadmap =
            fs::read_to_string(crate::workspace_root().join(ROADMAP)).expect("the roadmap");
        let doomed = doomed_crates(&roadmap).expect("the list is there");
        for name in [
            "verbatim-core",
            "verbatim-outpost-logic",
            "verbatim-supervisor",
        ] {
            assert!(
                doomed.iter().any(|known| known == name),
                "{name} in {doomed:?}"
            );
        }
        assert!(
            !doomed
                .iter()
                .any(|known| known == "verbatim-app" || known == "verbatim-e2e")
        );
        // When the deletions land and the list changes, change the names
        // this test pins to crates the list still deletes.
    }
}
