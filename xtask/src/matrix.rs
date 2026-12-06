//! The `cargo xtask ci` scan of the real-API matrix
//! (`docs/design/rewrite/scenarios.md`, "Its build check"), on every host:
//!
//! - Each `supported <module>` cell names a module of the matrix crate
//!   (`crates/verbatim-api-matrix/src/<path>.rs` or `<path>/mod.rs`)
//!   holding a test for each outcome its row's kind requires.
//! - Each test in the matrix crate is in a module a cell names, under one
//!   of that row kind's outcomes.
//! - Each `live:` line names a heading of
//!   `books/dev/src/reference/uia-bugs.md`.
//!
//! The rows themselves, against the lists they mirror and the phase files,
//! are `verbatim-model`'s unit test's.

use std::collections::BTreeMap;
use std::path::Path;

use verbatim_model::matrix::{Row, Status, parse};

/// The matrix's file, from the workspace root.
const FILE: &str = "crates/verbatim-model/matrix.txt";
/// The matrix crate's sources, from the workspace root.
const CRATE: &str = "crates/verbatim-api-matrix/src";
/// The faults a `live:` line names, from the workspace root.
const BUGS: &str = "books/dev/src/reference/uia-bugs.md";

/// Runs the scan over the workspace at `root`.
pub fn check(root: &Path) -> Result<(), String> {
    let read = |path: &Path| {
        std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))
    };
    let (rows, problems) = parse(&read(&root.join(FILE))?);
    if !problems.is_empty() {
        return Err(problems.join("\n"));
    }
    let crate_root = root.join(CRATE);
    let mut modules = BTreeMap::new();
    collect_modules(&crate_root, &crate_root, &mut modules)?;
    let headings = headings(&read(&root.join(BUGS))?);
    let problems = scan(&rows, &modules, &headings);
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

/// Reads every source file under `folder` into `modules`, keyed by its
/// module's path within the crate (`lib.rs` is the empty path).
fn collect_modules(
    crate_root: &Path,
    folder: &Path,
    modules: &mut BTreeMap<String, String>,
) -> Result<(), String> {
    let entries =
        std::fs::read_dir(folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    for entry in entries {
        let path = entry
            .map_err(|error| format!("{}: {error}", folder.display()))?
            .path();
        if path.is_dir() {
            collect_modules(crate_root, &path, modules)?;
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            let relative = path
                .strip_prefix(crate_root)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            let mut parts: Vec<String> = relative
                .with_extension("")
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect();
            if parts
                .last()
                .is_some_and(|last| last == "mod" || last == "lib")
            {
                parts.pop();
            }
            let source = std::fs::read_to_string(&path)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            modules.insert(parts.join("::"), source);
        }
    }
    Ok(())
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

/// The names of the `#[test]` functions in `source`: each `fn` on the
/// first line after a `#[test]` that is not another attribute.
fn tests(source: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut marked = false;
    for line in source.lines().map(str::trim) {
        if line == "#[test]" {
            marked = true;
        } else if marked && !line.starts_with("#[") {
            if let Some(name) = line
                .strip_prefix("fn ")
                .or_else(|| line.strip_prefix("pub fn "))
                .and_then(|rest| rest.split('(').next())
            {
                found.push(name.trim().to_owned());
            }
            marked = false;
        }
    }
    found
}

/// Every problem, one line each, given the rows, the matrix crate's
/// modules by path with their sources, and the headings of the faults
/// document.
fn scan(rows: &[Row], modules: &BTreeMap<String, String>, headings: &[String]) -> Vec<String> {
    let mut problems = Vec::new();
    // The outcomes each named module must hold, from every cell naming it.
    let mut named: BTreeMap<&str, Vec<&'static str>> = BTreeMap::new();
    for row in rows {
        let at = format!("{FILE}:{}: `{} {}`", row.line, row.kind.word(), row.name);
        for cell in &row.cells {
            if let Status::Supported { module } = cell {
                named
                    .entry(module.as_str())
                    .or_default()
                    .extend(row.kind.outcomes());
                match modules.get(module) {
                    None => problems.push(format!(
                        "{at}: names module `{module}`, which is not in {CRATE}"
                    )),
                    Some(source) => {
                        let held = tests(source);
                        for outcome in row.kind.outcomes() {
                            if !held.iter().any(|test| test == outcome) {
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
        for test in tests(source) {
            let allowed = named.get(path.as_str());
            if !allowed.is_some_and(|outcomes| outcomes.contains(&test.as_str())) {
                let shown = if path.is_empty() {
                    "the crate's root"
                } else {
                    path
                };
                problems.push(format!(
                    "{CRATE}: test `{test}` in `{shown}` is named by no cell of {FILE}"
                ));
            }
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use verbatim_model::matrix::RowKind;

    use super::*;

    fn row(kind: RowKind, name: &str, cell: Status, live: &[&str]) -> Row {
        let na = || Status::NotApplicable {
            reason: "none".to_owned(),
        };
        Row {
            kind,
            name: name.to_owned(),
            line: 3,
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

    const READ_TESTS: &str =
        "#[test]\nfn value() {}\n\n#[test]\n#[ignore]\nfn missing() {}\n#[test]\nfn gone() {}\n";

    #[test]
    fn a_supported_cell_whose_module_holds_its_outcomes_passes() {
        let rows = [row(RowKind::Read, "Name", supported("uia::read_name"), &[])];
        assert_eq!(
            scan(
                &rows,
                &modules(&[("", ""), ("uia::read_name", READ_TESTS)]),
                &[]
            ),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_supported_cell_with_no_module_fails() {
        let rows = [row(RowKind::Read, "Name", supported("uia::read_name"), &[])];
        assert_eq!(
            scan(&rows, &modules(&[("", "")]), &[]),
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
            scan(&rows, &modules(&[("uia::step_read", source)]), &[]),
            vec![format!(
                "{FILE}:3: `step Read`: module `uia::step_read` has no test `hang`, which a step row needs"
            )]
        );
    }

    #[test]
    fn a_test_no_cell_names_fails() {
        let rows = [row(RowKind::Read, "Name", supported("uia::read_name"), &[])];
        let extra = format!("{READ_TESTS}#[test]\nfn order() {{}}\n");
        assert_eq!(
            scan(
                &rows,
                &modules(&[
                    ("uia::read_name", &extra),
                    ("msaa::stray", "#[test]\nfn value() {}\n")
                ]),
                &[]
            ),
            vec![
                format!("{CRATE}: test `value` in `msaa::stray` is named by no cell of {FILE}"),
                format!("{CRATE}: test `order` in `uia::read_name` is named by no cell of {FILE}"),
            ]
        );
    }

    #[test]
    fn a_live_line_must_name_a_heading_of_the_faults() {
        let headings = headings("# Faults\n\n### A known fault\n\ntext # not a heading\n");
        assert_eq!(
            headings,
            vec!["Faults".to_owned(), "A known fault".to_owned()]
        );
        let na = Status::NotApplicable {
            reason: "none".to_owned(),
        };
        let rows = [row(
            RowKind::Read,
            "UiaProvider",
            na,
            &["A known fault", "An unknown fault"],
        )];
        assert_eq!(
            scan(&rows, &modules(&[]), &headings),
            vec![format!(
                "{FILE}:3: `read UiaProvider`: `live: An unknown fault` names no heading of {BUGS}"
            )]
        );
    }

    #[test]
    fn the_workspace_passes_the_scan() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        assert_eq!(check(&root), Ok(()));
    }
}
