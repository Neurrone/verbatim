//! The scan of the real-API matrix, which `cargo xtask`'s repository checks run
//! through cargo (`matrix_scan` in `xtask/src/ci.rs`), on every host. It is a
//! program of its own since it reads the readers' tables, so that a change to a
//! reader builds this and not xtask. It prints a line for each problem on the
//! standard error, and fails where there is one:
//!
//! - Each `supported <module>` cell names a module of the matrix crate
//!   holding a test for each outcome its row's kind requires
//!   ([`file::Row::outcomes`]). A read that cannot miss
//!   through the cell's API has no `missing`. A read whose `gone` is its
//!   column's `step Read`'s (`Row::gone_is_step_reads`) has no `gone`, and
//!   that row's cell in its column, `msaa`'s for `ia2`, must be supported, since
//!   its module's `gone` test covers it. A read of a property the `step Read` module's
//!   `SET` holds has no `value`, which that module's `value` test reads and
//!   asserts. The modules
//!   are those the crate compiles: each `mod <name>;` from `lib.rs` down,
//!   in `<name>.rs` or `<name>/mod.rs` beside its parent's file, or in its
//!   parent's folder for `lib.rs` and `mod.rs`. A module written inline,
//!   `mod <name> { ... }`, is refused, as its tests are not read, but for a row of
//!   plain reads (`reads!`), which is a module with the tests that it names.
//! - A read that the file leaves out has its module for each API that the property
//!   table reads it by ([`file::unwritten`]).
//! - Each test in the matrix crate is in a module a cell names, under one
//!   of that row kind's outcomes, but for a column's `facts` module
//!   (`<column>::facts`, such as `messages::facts`, and `contract::facts`
//!   for `uia-remote`) and the modules inside it, whose tests pin how
//!   Windows answers the single calls its column's cells rest on, named by
//!   what they pin. A test is `#[test]` alone on its line, with any other
//!   attributes on their own lines, and then `fn <name>(`; any other
//!   `#[test]` is refused rather than missed.
//! - Each `live:` line names a heading of
//!   `books/dev/src/reference/uia-bugs.md`.
//! - The contract suite's check: each kind of step the outposts' emitter
//!   table runs as a program (`<Kind> => Bound::` in its rows) has its
//!   row's `uia-remote` cell `supported contract`, and each such cell's
//!   kind is in the table; and each has the case `contract` in the
//!   module `contract::step_<kind>` of the matrix crate.
//! - Each line of the file's `system` blocks, what Verbatim relies on of
//!   Windows beside the accessibility APIs, names its test or its phase
//!   ([`system`]).
//!
//! The rows themselves, against the lists they mirror and the phase files,
//! are [`file`]'s unit test's.
//!
//! Tier: tool. One thread, which reads files and nothing else.

#![cfg_attr(test, allow(clippy::wildcard_enum_match_arm))]
// A developer's tool, never shipped or run by Verbatim, held to the
// test code's rules.
#![allow(
    unsafe_code,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::disallowed_methods,
    clippy::exit,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::map_err_ignore,
    clippy::panic,
    clippy::panic_in_result_fn,
    clippy::string_slice,
    clippy::unreachable,
    clippy::unwrap_in_result,
    clippy::unwrap_used
)]

use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;

mod file;
mod system;

use file::{Row, RowKind, Status, parse};

/// The matrix's file, from the workspace root.
const FILE: &str = "crates/deterministic/verbatim-protocol/matrix.txt";
/// The matrix crate's sources, from the workspace root.
const CRATE: &str = "crates/verbatim-api-matrix/src";
/// The faults a `live:` line names, from the workspace root.
const BUGS: &str = "books/dev/src/reference/uia-bugs.md";
/// The emitter table's rows, from the workspace root.
const TABLE: &str = "crates/deterministic/verbatim-reader-rules/src/execute/steps.rs";
/// The one test of a contract case.
const CASE: &str = "contract";

fn main() -> ExitCode {
    match check(xtask::workspace_root()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(problems) => {
            eprintln!("{problems}");
            ExitCode::FAILURE
        }
    }
}

/// Runs the scan over the workspace at `root`.
fn check(root: &Path) -> Result<(), String> {
    let read = |path: &Path| {
        std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))
    };
    let text = read(&root.join(FILE))?;
    let (mut rows, problems) = parse(&text);
    if !problems.is_empty() {
        return Err(problems.join("\n"));
    }
    rows.extend(file::unwritten(&rows));
    let crate_root = root.join(CRATE);
    let (modules, mut problems) = crate_modules(&crate_root.join("lib.rs"), &|path| {
        std::fs::read_to_string(path).ok()
    });
    let headings = headings(&read(&root.join(BUGS))?);
    let kinds = table_kinds(&read(&root.join(TABLE))?);
    let (named, unmet) =
        system::check(&text, &|path| std::fs::read_to_string(root.join(path)).ok());
    problems.extend(unmet);
    problems.extend(scan(&rows, &named, &modules, &headings, &kinds));
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

/// The crate's modules from its root file `lib`, keyed by their paths
/// within the crate (`lib.rs` is the empty path), each with its source, as
/// `read` gives a file; and a problem for each declared module with no
/// file and each inline module.
fn crate_modules(
    lib: &Path,
    read: &dyn Fn(&Path) -> Option<String>,
) -> (BTreeMap<String, String>, Vec<String>) {
    let mut modules = BTreeMap::new();
    let mut problems = Vec::new();
    let Some(folder) = lib.parent() else {
        return (modules, vec![format!("{}: no folder", lib.display())]);
    };
    let mut pending = vec![(String::new(), lib.to_path_buf(), folder.to_path_buf())];
    while let Some((path, file, folder)) = pending.pop() {
        let Some(source) = read(&file) else {
            problems.push(format!("{}: cannot be read", file.display()));
            continue;
        };
        for (number, line) in source.lines().enumerate() {
            let Some((name, inline)) = declared(line) else {
                continue;
            };
            if inline {
                problems.push(format!(
                    "{}:{}: module `{name}` is written inline, which the scan does not read",
                    file.display(),
                    number + 1
                ));
                continue;
            }
            let child = if path.is_empty() {
                name.to_owned()
            } else {
                format!("{path}::{name}")
            };
            let flat = folder.join(format!("{name}.rs"));
            let nested = folder.join(name).join("mod.rs");
            let (found, inner) = if read(&flat).is_some() {
                (flat, folder.join(name))
            } else if read(&nested).is_some() {
                (nested, folder.join(name))
            } else {
                problems.push(format!(
                    "{}:{}: module `{name}` has no file",
                    file.display(),
                    number + 1
                ));
                continue;
            };
            pending.push((child, found, inner));
        }
        for (name, tests) in plain_reads(&source) {
            modules.insert(format!("{path}::{name}"), tests);
        }
        modules.insert(path, source);
    }
    (modules, problems)
}

/// The modules that `source`'s rows of plain reads make, `reads! {` to the `}` at the
/// start of a line, each with the tests of its outcomes as a module of its own would
/// hold them.
fn plain_reads(source: &str) -> Vec<(String, String)> {
    let mut made: Vec<(String, String)> = Vec::new();
    let rows = source.lines().skip_while(|line| *line != "reads! {");
    for line in rows.skip(1).take_while(|line| *line != "}") {
        if let Some(row) = line.trim().strip_suffix(" {") {
            let module = row.split(' ').next().unwrap_or_default();
            made.push((module.to_owned(), String::new()));
        } else if let Some((outcome, _)) = line.trim().split_once(':')
            && outcome.chars().all(|c| c.is_ascii_lowercase())
            && let Some((_, tests)) = made.last_mut()
        {
            tests.extend(["#[test]\n#[ignore]\nfn ", outcome, "() {}\n"]);
        }
    }
    made
}

/// The module a line declares, and whether it is written inline; none for one that a
/// macro's rows name ([`plain_reads`]).
fn declared(line: &str) -> Option<(&str, bool)> {
    let line = line.trim();
    let line = ["pub(crate) ", "pub(super) ", "pub "]
        .iter()
        .find_map(|visibility| line.strip_prefix(visibility))
        .unwrap_or(line);
    let rest = line
        .strip_prefix("mod ")
        .filter(|rest| !rest.starts_with('$'))?;
    if let Some(name) = rest.strip_suffix(';') {
        return Some((name.trim(), false));
    }
    rest.ends_with('{')
        .then(|| (rest.trim_end_matches('{').trim(), true))
}

/// Whether the module at `path` is a column's `facts`, `<column>::facts`, or
/// one inside it, whose tests no cell names; the `uia-remote` column's module is
/// `contract`.
fn is_facts(path: &str) -> bool {
    let mut names = path.split("::");
    let column = names.next().unwrap_or_default();
    names.next() == Some("facts") && (column == "contract" || file::COLUMNS.contains(&column))
}

/// The text of each heading line of a Markdown document.
fn headings(document: &str) -> Vec<String> {
    document
        .lines()
        .filter_map(|line| {
            let text = line.trim_start_matches('#');
            (text.len() < line.len() && text.starts_with(' ')).then(|| text.trim().to_owned())
        })
        .collect()
}

/// The kinds of step the emitter table declares, each written
/// `<Kind> => Bound::` at the start of its line.
fn table_kinds(source: &str) -> Vec<String> {
    source
        .lines()
        .filter_map(|line| line.trim().split_once(" => Bound::"))
        .filter(|(kind, _)| kind.chars().all(char::is_alphanumeric))
        .map(|(kind, _)| kind.to_owned())
        .collect()
}

/// The contract suite's module of a kind of step: `contract::step_` and
/// the kind's name in snake case.
fn contract_module(kind: &str) -> String {
    format!("contract::step{}", snake(kind))
}

/// `name` in snake case, an underscore before each of its words.
fn snake(name: &str) -> String {
    let mut words = String::new();
    for character in name.chars() {
        if character.is_uppercase() {
            words.push('_');
        }
        words.extend(character.to_lowercase());
    }
    words
}

/// A `#[test]` function.
#[derive(Debug, PartialEq, Eq)]
struct Test {
    name: String,
    /// Whether it is `#[ignore]`d.
    ignored: bool,
}

/// The `#[test]` functions in `source`, each `#[test]` alone
/// on its line and its `fn <name>(` on the first line after it that is not
/// another attribute; and the line number of each `#[test]` written
/// otherwise, which the scan refuses rather than miss.
fn tests(source: &str) -> (Vec<Test>, Vec<usize>) {
    let mut found = Vec::new();
    let mut unread = Vec::new();
    let mut marked = None;
    let mut ignored = false;
    for (number, line) in source.lines().map(str::trim).enumerate() {
        if line == "#[test]" {
            ignored = false;
            if let Some(at) = marked.replace(number + 1) {
                unread.push(at);
            }
        } else if line.contains("#[test]") {
            unread.push(number + 1);
        } else if marked.is_some() && line.starts_with("#[") {
            ignored |= line.starts_with("#[ignore");
        } else if let Some(at) = marked {
            let name = line
                .strip_prefix("fn ")
                .and_then(|rest| rest.split_once('('))
                .map(|(name, _)| name.trim())
                .filter(|name| !name.is_empty());
            match name {
                // A macro's, which its rows name ([`plain_reads`]).
                Some(name) if name.starts_with('$') => {}
                Some(name) => found.push(Test {
                    name: name.to_owned(),
                    ignored,
                }),
                None => unread.push(at),
            }
            marked = None;
        }
    }
    unread.extend(marked);
    (found, unread)
}

/// Every problem, one line each, given the rows, the paths of the matrix
/// crate's tests that the `system` blocks name, the crate's modules by path
/// with their sources, the headings of the faults document and the kinds of
/// the emitter table.
fn scan(
    rows: &[Row],
    system: &[&str],
    modules: &BTreeMap<String, String>,
    headings: &[String],
    kinds: &[String],
) -> Vec<String> {
    let mut problems = Vec::new();
    // The outcomes each named module must hold, from every cell naming it.
    let mut named: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for (module, test) in system.iter().filter_map(|path| path.rsplit_once("::")) {
        named.entry(module.to_owned()).or_default().push(test);
    }
    let contract_column = file::COLUMNS
        .iter()
        .position(|&column| column == file::CONTRACT_COLUMN);
    for kind in kinds {
        let row = rows
            .iter()
            .find(|row| row.kind == RowKind::Step && &row.name == kind);
        let contract = row
            .zip(contract_column)
            .is_some_and(|(row, column)| row.cells.get(column) == Some(&Status::SupportedContract));
        if !contract {
            problems.push(format!(
                "{TABLE}: `{kind}` runs as a program, but its row's `uia-remote` cell is not `supported contract`"
            ));
        }
        let module = contract_module(kind);
        let held = modules.get(&module).map(|source| tests(source).0);
        if !held.is_some_and(|held| held.iter().any(|test| test.name == CASE)) {
            problems.push(format!(
                "{TABLE}: `{kind}` runs as a program, but module `{module}` of {CRATE} has no case `{CASE}`"
            ));
        }
        named.entry(module).or_default().push(CASE);
    }
    for row in rows {
        let at = match row.line {
            Some(line) => format!("{FILE}:{line}: `{} {}`", row.kind.word(), row.name),
            None => format!("{FILE} leaves out `{} {}`", row.kind.word(), row.name),
        };
        for (column, cell) in row.cells.iter().enumerate() {
            if cell == &Status::SupportedContract && !kinds.contains(&row.name) {
                problems.push(format!(
                    "{at}: `supported contract`, but {TABLE} runs no `{}` as a program",
                    row.name
                ));
            }
            if let Status::Supported { module } = cell {
                let outcomes = cell_outcomes((rows, modules), row, column, (&at, &mut problems));
                named
                    .entry(module.clone())
                    .or_default()
                    .extend(outcomes.iter().copied());
                match modules.get(module) {
                    None => problems.push(format!(
                        "{at}: names module `{module}`, which is not in {CRATE}"
                    )),
                    Some(source) => {
                        let (held, _) = tests(source);
                        for outcome in &outcomes {
                            if !held.iter().any(|test| test.name == *outcome) {
                                problems.push(format!(
                                    "{at}: module `{module}` has no test `{outcome}`, which a {} row needs",
                                    row.kind.word()
                                ));
                            }
                        }
                    }
                }
            }
        }
        for heading in &row.live {
            if !headings.contains(heading) {
                problems.push(format!(
                    "{at}: `live: {heading}` names no heading of {BUGS}"
                ));
            }
        }
    }
    for (path, source) in modules {
        let shown = if path.is_empty() {
            "the crate's root"
        } else {
            path
        };
        let (held, unread) = tests(source);
        for test in held.iter().filter(|_| !is_facts(path)) {
            let allowed = named.get(path);
            if !allowed.is_some_and(|outcomes| outcomes.contains(&test.name.as_str())) {
                problems.push(format!(
                    "{CRATE}: test `{}` in `{shown}` is named by no cell of {FILE}",
                    test.name
                ));
            }
        }
        for line in unread {
            problems.push(format!(
                "{CRATE}: `{shown}` line {line}: a `#[test]` the scan cannot read; write it alone on its line, then `fn <name>(`"
            ));
        }
    }
    problems
}

/// The outcomes the module of `row`'s supported cell in `column` holds one
/// test of each: its row's, but for a read of a property the column's
/// `step Read` module's `SET` holds, whose `value` that module's test reads
/// and asserts. A read whose `gone` is `step Read`'s has a problem when
/// that row's cell in its column, `msaa`'s for `ia2`, is not supported, as
/// nothing tests it.
fn cell_outcomes(
    (rows, modules): (&[Row], &BTreeMap<String, String>),
    row: &Row,
    column: usize,
    (at, problems): (&str, &mut Vec<String>),
) -> Vec<&'static str> {
    let mut outcomes = row.outcomes(column).to_vec();
    if row.kind != RowKind::Read {
        return outcomes;
    }
    let step_read = |name| {
        rows.iter()
            .find(|each| each.kind == RowKind::Step && each.name == "Read")
            .and_then(|each| {
                match each
                    .cells
                    .get(file::COLUMNS.iter().position(|column| *column == name)?)
                {
                    Some(Status::Supported { module }) => Some(module),
                    _ => None,
                }
            })
    };
    let name = file::COLUMNS.get(column).copied().unwrap_or_default();
    // An object is reached through MSAA before `IAccessible2` is asked.
    let reached_by = if name == "ia2" { "msaa" } else { name };
    if row.gone_is_step_reads(column) && step_read(reached_by).is_none() {
        problems.push(format!(
            "{at}: its `gone` is `step Read`'s, whose cell in its column is not supported"
        ));
    }
    let read_by_step = step_read(name)
        .and_then(|module| modules.get(module))
        .is_some_and(|source| read_set(source).contains(&row.name));
    if read_by_step {
        outcomes.retain(|outcome| *outcome != "value");
    }
    outcomes
}

/// The properties a `step Read` module's `value` test reads: those its
/// `const SET` line names as `PropertyId::<Name>`.
fn read_set(source: &str) -> Vec<String> {
    let Some(line) = source.lines().find(|line| line.starts_with("const SET:")) else {
        return Vec::new();
    };
    line.split("PropertyId::")
        .skip(1)
        .map(|rest| {
            rest.chars()
                .take_while(char::is_ascii_alphanumeric)
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(kind: RowKind, name: &str, cell: Status, live: &[&str]) -> Row {
        let na = || Status::NotApplicable;
        Row {
            kind,
            name: name.to_owned(),
            line: Some(3),
            cells: [cell, na(), na(), na(), na(), na(), na()],
            live: live.iter().map(|&heading| heading.to_owned()).collect(),
        }
    }

    fn supported(module: &str) -> Status {
        Status::Supported {
            module: module.to_owned(),
        }
    }

    fn modules(entries: &[(&str, &str)]) -> BTreeMap<String, String> {
        entries
            .iter()
            .map(|&(path, source)| (path.to_owned(), source.to_owned()))
            .collect()
    }

    /// The file and the matrix crate as they stand agree, so that a new property with
    /// no test of its read fails here too.
    #[test]
    fn the_workspaces_matrix_has_no_problem() {
        assert_eq!(check(xtask::workspace_root()), Ok(()));
    }

    /// A row of plain reads is a module with a test for each outcome it names; the
    /// macro's own `mod` and `fn` are none.
    #[test]
    fn a_row_of_plain_reads_is_a_module_with_its_tests() {
        let uia = "mod facts;\n\nreads! {\n    Uia:\n    read_name Name start {\n        /// None: empty.\n        missing: Bare => text(\"value: {\");\n    }\n    read_cell Cell start {\n        value:\n            Level => cell(1);\n        missing: Bare => None;\n    }\n}\n";
        let files = |path: &Path| match path.to_str()?.replace('\\', "/").as_str() {
            "src/lib.rs" => Some("mod uia;\nmod plain;\n".to_owned()),
            "src/uia/mod.rs" => Some(uia.to_owned()),
            "src/uia/facts.rs" => Some(String::new()),
            "src/plain.rs" => Some(
                "macro_rules! reads {\n mod $module {\n#[test]\nfn $outcome() {}\n}\n}\n"
                    .to_owned(),
            ),
            _ => None,
        };
        let (modules, problems) = crate_modules(Path::new("src/lib.rs"), &files);
        assert_eq!(problems, Vec::<String>::new());
        let names = |module: &str| {
            let (held, unread) = tests(modules.get(module).expect("the module"));
            assert_eq!(unread, Vec::<usize>::new());
            held.into_iter().map(|test| test.name).collect::<Vec<_>>()
        };
        assert_eq!(names("uia::read_name"), ["missing"]);
        assert_eq!(names("uia::read_cell"), ["value", "missing"]);
        assert_eq!(names("plain"), [""; 0]);
    }

    /// A read that the file leaves out still needs its module and each of its tests,
    /// for each API that the property table reads it by and no other.
    #[test]
    fn a_read_left_out_of_the_file_needs_its_tests() {
        let step = |name: &str| format!("{name}::step_read");
        let mut rows = vec![row(RowKind::Step, "Read", supported(&step("uia")), &[])];
        rows[0].cells[2] = supported(&step("msaa"));
        let left_out = file::unwritten(&rows).into_iter();
        rows.extend(left_out.filter(|row| ["Description", "ItemStatus"].contains(&&*row.name)));
        let modules = modules(&[
            ("uia::step_read", STEP_READ_TESTS),
            ("msaa::step_read", STEP_READ_TESTS),
            ("uia::read_description", "#[test]\nfn value() {}\n"),
            ("msaa::read_description", READ_TESTS),
        ]);
        assert_eq!(
            scan(&rows, &[], &modules, &[], &[]),
            [
                format!(
                    "{FILE} leaves out `read Description`: module `uia::read_description` has no test `missing`, which a read row needs"
                ),
                format!(
                    "{FILE} leaves out `read ItemStatus`: names module `uia::read_item_status`, which is not in {CRATE}"
                ),
            ]
        );
    }

    /// A UI Automation read's tests: its `gone` is `step Read`'s.
    const READ_TESTS: &str = "#[test]\nfn value() {}\n\n#[test]\n#[ignore]\nfn missing() {}\n";

    /// A `step Read` module whose `value` test reads no property of a row.
    const STEP_READ_TESTS: &str =
        "#[test]\nfn value() {}\n#[test]\nfn gone() {}\n#[test]\nfn hang() {}\n";

    /// A read row of `name` in the UI Automation column, with that column's
    /// `step Read` row.
    fn read_rows(name: &str, module: &str) -> [Row; 2] {
        [
            row(RowKind::Read, name, supported(module), &[]),
            row(RowKind::Step, "Read", supported("uia::step_read"), &[]),
        ]
    }

    /// `modules` with the `step Read` module of [`STEP_READ_TESTS`].
    fn with_step_read(entries: &[(&str, &str)]) -> BTreeMap<String, String> {
        let mut held = modules(entries);
        held.insert("uia::step_read".to_owned(), STEP_READ_TESTS.to_owned());
        held
    }

    /// A column's `facts` module holds tests no cell names, each named by
    /// what it pins; one elsewhere, a `facts` at the top or under a module
    /// no column names, is refused, and a `#[test]` the scan cannot read is
    /// refused in either.
    #[test]
    fn a_facts_modules_tests_need_no_cell() {
        let rows = read_rows("Name", "uia::read_name");
        let facts = "#[test]\nfn a_line_break_is_on_the_line_it_ends() {}\n";
        let held =
            |path| with_step_read(&[("", ""), ("uia::read_name", READ_TESTS), (path, facts)]);
        for path in [
            "messages::facts",
            "contract::facts",
            "contract::facts::fields",
        ] {
            assert_eq!(
                scan(&rows, &[], &held(path), &[], &[]),
                Vec::<String>::new(),
                "{path}"
            );
        }
        for path in [
            "messages::notes",
            "facts",
            "common::facts",
            "messages::read_name::facts",
        ] {
            assert_eq!(
                scan(&rows, &[], &held(path), &[], &[]),
                vec![format!(
                    "{CRATE}: test `a_line_break_is_on_the_line_it_ends` in `{path}` is named by no cell of {FILE}"
                )],
                "{path}"
            );
        }
        let unread = with_step_read(&[("messages::facts", "#[test] fn inline() {}\n")]);
        assert_eq!(
            scan(&rows[1..], &[], &unread, &[], &[]),
            vec![format!(
                "{CRATE}: `messages::facts` line 1: a `#[test]` the scan cannot read; write it alone on its line, then `fn <name>(`"
            )]
        );
    }

    /// A read that cannot miss through its cell's API holds no `missing`: a
    /// `missing` is a test no cell names.
    #[test]
    fn a_read_that_cannot_miss_holds_no_missing_test() {
        let rows = read_rows("RawWindow", "uia::read_raw_window");
        let source = "#[test]\nfn value() {}\n";
        let module = |source| with_step_read(&[("", ""), ("uia::read_raw_window", source)]);
        assert_eq!(
            scan(&rows, &[], &module(source), &[], &[]),
            Vec::<String>::new()
        );
        assert_eq!(
            scan(&rows, &[], &module(READ_TESTS), &[], &[]),
            vec![format!(
                "{CRATE}: test `missing` in `uia::read_raw_window` is named by no cell of {FILE}"
            )]
        );
    }

    /// A read whose `gone` is its column's `step Read`'s holds no `gone`,
    /// and needs that row's cell in its column supported.
    #[test]
    fn a_reads_gone_is_step_reads_and_needs_its_cell() {
        let rows = read_rows("Name", "uia::read_name");
        let with_gone = format!("{READ_TESTS}#[test]\nfn gone() {{}}\n");
        assert_eq!(
            scan(
                &rows,
                &[],
                &with_step_read(&[("uia::read_name", &with_gone)]),
                &[],
                &[]
            ),
            vec![format!(
                "{CRATE}: test `gone` in `uia::read_name` is named by no cell of {FILE}"
            )]
        );
        assert_eq!(
            scan(
                &rows[..1],
                &[],
                &modules(&[("uia::read_name", READ_TESTS)]),
                &[],
                &[]
            ),
            vec![format!(
                "{FILE}:3: `read Name`: its `gone` is `step Read`'s, whose cell in its column is not supported"
            )]
        );
    }

    /// A read of a property the `step Read` module's `SET` holds has no
    /// `value` test, which that module's `value` reads and asserts.
    #[test]
    fn a_read_that_step_read_reads_holds_no_value_test() {
        let rows = read_rows("Name", "uia::read_name");
        let step_read = format!(
            "const SET: [PropertyId; 2] = [PropertyId::Name, PropertyId::Role];\n{STEP_READ_TESTS}"
        );
        let held = |read: &str| {
            modules(&[
                ("uia::read_name", read),
                ("uia::step_read", step_read.as_str()),
            ])
        };
        let missing = "#[test]\nfn missing() {}\n";
        assert_eq!(
            scan(&rows, &[], &held(missing), &[], &[]),
            Vec::<String>::new()
        );
        assert_eq!(
            scan(&rows, &[], &held(READ_TESTS), &[], &[]),
            vec![format!(
                "{CRATE}: test `value` in `uia::read_name` is named by no cell of {FILE}"
            )]
        );
        assert_eq!(read_set(&step_read), ["Name", "Role"]);
    }

    #[test]
    fn a_supported_cell_with_no_module_fails() {
        let rows = read_rows("Name", "uia::read_name");
        assert_eq!(
            scan(&rows, &[], &with_step_read(&[("", "")]), &[], &[]),
            vec![format!(
                "{FILE}:3: `read Name`: names module `uia::read_name`, which is not in {CRATE}"
            )]
        );
    }

    #[test]
    fn a_module_missing_an_outcome_fails() {
        let rows = [row(RowKind::Step, "Read", supported("uia::step_read"), &[])];
        let source = "#[test]\nfn value() {}\n#[test]\nfn gone() {}\n";
        assert_eq!(
            scan(
                &rows,
                &[],
                &modules(&[("uia::step_read", source)]),
                &[],
                &[]
            ),
            vec![format!(
                "{FILE}:3: `step Read`: module `uia::step_read` has no test `hang`, which a step row needs"
            )]
        );
    }

    #[test]
    fn a_live_line_must_name_a_heading_of_the_faults() {
        let headings = headings("# Faults\n\n### A known fault\n\ntext # not a heading\n");
        assert_eq!(
            headings,
            vec!["Faults".to_owned(), "A known fault".to_owned()]
        );
        let na = Status::NotApplicable;
        let rows = [row(
            RowKind::Read,
            "UiaProvider",
            na,
            &["A known fault", "An unknown fault"],
        )];
        assert_eq!(
            scan(&rows, &[], &modules(&[]), &headings, &[]),
            vec![format!(
                "{FILE}:3: `read UiaProvider`: `live: An unknown fault` names no heading of {BUGS}"
            )]
        );
    }

    /// A file no `mod` declares is not compiled, so its tests are not read;
    /// a declared module with no file, and one written inline, are refused.
    #[test]
    fn the_modules_are_those_declared_from_the_crates_root() {
        let files: BTreeMap<&str, &str> = [
            ("m/lib.rs", "mod uia;\npub(crate) mod msaa;\nmod gone;\n"),
            ("m/uia/mod.rs", "pub mod read_name;\nmod inline {\n}\n"),
            ("m/uia/read_name.rs", READ_TESTS),
            ("m/msaa.rs", ""),
            ("m/stray.rs", "#[test]\nfn value() {}\n"),
        ]
        .into_iter()
        .collect();
        let read = |path: &Path| {
            let path = path.to_string_lossy().replace('\\', "/");
            files.get(path.as_str()).map(|&source| source.to_owned())
        };
        let (modules, problems) = crate_modules(Path::new("m/lib.rs"), &read);
        assert_eq!(
            modules.keys().map(String::as_str).collect::<Vec<_>>(),
            ["", "msaa", "uia", "uia::read_name"]
        );
        assert_eq!(
            problems,
            [
                "m/lib.rs:3: module `gone` has no file".to_owned(),
                format!(
                    "{}:2: module `inline` is written inline, which the scan does not read",
                    Path::new("m").join("uia").join("mod.rs").display()
                ),
            ]
        );
    }

    /// A `#[test]` written on one line with its function, or before a
    /// function the scan does not read as a test, is refused, not missed.
    #[test]
    fn a_test_the_scan_cannot_read_is_refused() {
        let source = "#[test] fn value() {}\n#[test]\npub(crate) fn gone() {}\n#[test]\n#[ignore]\nfn missing() {}\n";
        let missing = Test {
            name: "missing".to_owned(),
            ignored: true,
        };
        assert_eq!(tests(source), (vec![missing], vec![1, 2]));
        let rows = read_rows("Name", "uia::read_name");
        let problems = scan(
            &rows,
            &[],
            &with_step_read(&[("uia::read_name", source)]),
            &[],
            &[],
        );
        let unread = |line| {
            format!(
                "{CRATE}: `uia::read_name` line {line}: a `#[test]` the scan cannot read; write it alone on its line, then `fn <name>(`"
            )
        };
        assert_eq!(
            problems,
            [
                format!(
                    "{FILE}:3: `read Name`: module `uia::read_name` has no test `value`, which a read row needs"
                ),
                unread(1),
                unread(2),
            ]
        );
    }

    /// A kind the emitter table runs as a program needs its row's
    /// `uia-remote` cell `supported contract` and its case; a
    /// `supported contract` cell needs its kind in the table.
    #[test]
    fn a_kind_of_the_emitter_table_needs_its_contract_case() {
        let remote = |name: &str, cell: Status| {
            let mut row = row(RowKind::Step, name, Status::NotApplicable, &[]);
            row.cells[1] = cell;
            row
        };
        let kinds = ["ComparePoints".to_owned()];
        let case = "#[test]
#[ignore]
fn contract() {}
";
        let rows = [remote("ComparePoints", Status::SupportedContract)];
        let held = modules(&[("contract::step_compare_points", case)]);
        assert_eq!(scan(&rows, &[], &held, &[], &kinds), Vec::<String>::new());
        assert_eq!(
            scan(&rows, &[], &modules(&[]), &[], &kinds),
            vec![format!(
                "{TABLE}: `ComparePoints` runs as a program, but module `contract::step_compare_points` of {CRATE} has no case `contract`"
            )]
        );
        let planned = [remote(
            "ComparePoints",
            Status::Planned {
                phase: "browse".to_owned(),
                item: None,
            },
        )];
        assert_eq!(
            scan(&planned, &[], &held, &[], &kinds),
            vec![format!(
                "{TABLE}: `ComparePoints` runs as a program, but its row's `uia-remote` cell is not `supported contract`"
            )]
        );
        assert_eq!(
            scan(&rows, &[], &held, &[], &[]),
            vec![
                format!(
                    "{FILE}:3: `step ComparePoints`: `supported contract`, but {TABLE} runs no `ComparePoints` as a program"
                ),
                format!(
                    "{CRATE}: test `contract` in `contract::step_compare_points` is named by no cell of {FILE}"
                ),
            ]
        );
        assert_eq!(
            table_kinds(
                "table! {
    Caret => Bound::always_fits(54, 0, 0),
    // `<Kind> => Bound::` is no row.
    ReadText => Bound::always_fits(70, 28, MAX_UNITS),
"
            ),
            ["Caret", "ReadText"]
        );
    }
}
