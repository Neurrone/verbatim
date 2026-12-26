//! What each member reads and runs: the paths and programs its sources name.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::Value;

use super::Read;
use super::untested::untested;
use super::workspace::{Workspace, is_at_or_under};

/// Each string literal in `source`, between unescaped double quotes, with
/// whether it is the path of a `#[path = ...]` attribute or of an
/// `include!`, `include_str!` or `include_bytes!`, which rustc resolves
/// from the source file's folder.
pub fn literals(source: &str) -> Vec<(&str, bool)> {
    let mut literals = Vec::new();
    let mut rest = source;
    while let Some(start) = rest.find('"') {
        let after = &rest[start + 1..];
        let mut end = None;
        let mut escaped = false;
        for (index, character) in after.char_indices() {
            match character {
                '\\' if !escaped => escaped = true,
                '"' if !escaped => {
                    end = Some(index);
                    break;
                }
                '\n' => break,
                _ => escaped = false,
            }
        }
        let Some(end) = end else {
            rest = after;
            continue;
        };
        let before: String = source[..source.len() - rest.len() + start]
            .chars()
            .rev()
            .take(16)
            .filter(|character| !character.is_whitespace())
            .collect::<Vec<char>>()
            .into_iter()
            .rev()
            .collect();
        let module = ["#[path=", "include!(", "include_str!(", "include_bytes!("]
            .iter()
            .any(|opening| before.ends_with(opening));
        literals.push((&after[..end], module));
        rest = &after[end + 1..];
    }
    literals
}

/// `relative` resolved from the folder `base`, both from the workspace
/// root with `/` between their parts: `None` when it climbs above the root.
pub fn resolve(base: &str, relative: &str) -> Option<String> {
    let mut parts: Vec<&str> = base.split('/').filter(|part| !part.is_empty()).collect();
    for part in relative.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// The files and folders `package`, in the folder `dir`, reads, from its
/// source files `sources`, each its path from the workspace root and its
/// text: each `#[path]`, `include!`, `include_str!` or `include_bytes!`
/// literal resolved from the file's folder, and each other literal that
/// resolves from `dir` or from the workspace root to one of `known`, the
/// repository's files and folders, other than `dir` and the folders holding
/// it, the root among them, which so common a literal as `"."` or `".."`
/// names, and which only start a walk whose further steps are literals of
/// their own.
pub fn reads_of(
    package: &str,
    dir: &str,
    sources: &[(String, String)],
    known: &BTreeSet<String>,
) -> Vec<Read> {
    let mut reads = BTreeSet::new();
    for (path, text) in sources {
        let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
        for (literal, module) in literals(text) {
            if module {
                if let Some(target) = resolve(folder, literal) {
                    reads.insert((target, package.to_owned()));
                }
                continue;
            }
            for base in [dir, ""] {
                if let Some(target) = resolve(base, literal)
                    && !is_at_or_under(dir, &target)
                    && known.contains(&target)
                {
                    reads.insert((target, package.to_owned()));
                }
            }
        }
    }
    reads.into_iter().collect()
}

/// `files`, paths from the workspace root, and every folder holding one,
/// the root's own empty name aside.
pub fn with_folders<'a>(files: impl IntoIterator<Item = &'a str>) -> BTreeSet<String> {
    let mut known = BTreeSet::new();
    for file in files {
        let mut path = file;
        while !path.is_empty() && known.insert(path.to_owned()) {
            path = path.rsplit_once('/').map_or("", |(folder, _)| folder);
        }
    }
    known
}

/// The programs another member owns that `sources`, `package`'s files,
/// name as `<program>.exe` in a string literal, alone or as the last part
/// of a path (`r"{dir}\verbatim-synth-host.exe"`).
pub fn named_programs(
    workspace: &Workspace,
    package: &str,
    sources: &[(String, String)],
) -> BTreeSet<String> {
    let others: BTreeSet<&String> = workspace
        .programs
        .iter()
        .filter(|(owner, _)| owner.as_str() != package)
        .flat_map(|(_, programs)| programs)
        .collect();
    sources
        .iter()
        .flat_map(|(_, text)| literals(text))
        .filter_map(|(literal, _)| {
            literal
                .rsplit(['/', '\\'])
                .next()
                .and_then(|last| last.strip_suffix(".exe"))
        })
        .filter(|name| others.contains(&(*name).to_owned()))
        .map(str::to_owned)
        .collect()
}

/// Each member's `runs` declaration that the code contradicts: a program
/// of another member that it names as `<program>.exe` but does not
/// declare, and a declared name that is no other member's program, from
/// each member's sources `sources_of`.
pub fn undeclared_runs(
    workspace: &Workspace,
    sources_of: &BTreeMap<String, Vec<(String, String)>>,
) -> Vec<String> {
    let mut problems = Vec::new();
    let empty = BTreeSet::new();
    for (package, sources) in sources_of {
        let declared = workspace.runs.get(package).unwrap_or(&empty);
        for program in named_programs(workspace, package, sources) {
            if !declared.contains(&program) {
                problems.push(format!(
                    "{package} names {program}.exe, another package's program, but does not declare it in [package.metadata.verbatim] runs"
                ));
            }
        }
        for program in declared {
            let owned_elsewhere = workspace
                .programs
                .iter()
                .any(|(owner, programs)| owner != package && programs.contains(program));
            if !owned_elsewhere {
                problems.push(format!(
                    "{package} declares that it runs {program}, which is no other package's program"
                ));
            }
        }
    }
    problems
}

/// Each member's `.rs` files under `root`, nested members' left to them.
///
/// # Errors
///
/// When a folder or a source file cannot be read.
pub fn sources(
    root: &Path,
    workspace: &Workspace,
) -> Result<BTreeMap<String, Vec<(String, String)>>, String> {
    let mut all = BTreeMap::new();
    for (package, dir) in &workspace.dirs {
        let mut sources = Vec::new();
        collect_sources(root, dir, workspace, package, &mut sources)?;
        all.insert(package.clone(), sources);
    }
    Ok(all)
}

/// The files and folders every member reads, from `sources`, given the
/// repository's files and folders `known` ([`reads_of`]).
pub fn reads(
    workspace: &Workspace,
    sources: &BTreeMap<String, Vec<(String, String)>>,
    known: &BTreeSet<String>,
) -> Vec<Read> {
    sources
        .iter()
        .flat_map(|(package, files)| reads_of(package, &workspace.dirs[package], files, known))
        .collect()
}

/// The check `ci` and `check` run among the repository checks: every
/// member's `runs` matches the programs its code names, and no target left
/// out of the tests holds one ([`untested`]).
///
/// # Errors
///
/// Each contradiction, or why the workspace could not be read.
pub fn check_runs(root: &Path, metadata: &Value) -> Result<(), String> {
    let workspace = Workspace::from_metadata(metadata)?;
    let sources = sources(root, &workspace)?;
    let mut problems = undeclared_runs(&workspace, &sources);
    problems.extend(untested(metadata, &sources));
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

/// Adds to `sources` the `.rs` files under the folder `dir` of `root` that
/// belong to `package`, each with its text.
fn collect_sources(
    root: &Path,
    dir: &str,
    workspace: &Workspace,
    package: &str,
    sources: &mut Vec<(String, String)>,
) -> Result<(), String> {
    let folder = root.join(dir);
    let entries = std::fs::read_dir(&folder).map_err(|error| format!("{dir}: {error}"))?;
    for entry in entries {
        let entry = entry.map_err(|error| format!("{dir}: {error}"))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = if dir.is_empty() {
            name.clone()
        } else {
            format!("{dir}/{name}")
        };
        let kind = entry
            .file_type()
            .map_err(|error| format!("{path}: {error}"))?;
        if kind.is_dir() {
            if name != "target" && workspace.package_of(&path) == Some(package) {
                collect_sources(root, &path, workspace, package, sources)?;
            }
        } else if kind.is_file()
            && Path::new(&name)
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("rs"))
        {
            let text = std::fs::read_to_string(entry.path())
                .map_err(|error| format!("{path}: {error}"))?;
            sources.push((path, text));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reach::tests::{files, reach, set, workspace};

    /// A file a member reads, by itself or through a folder that holds it,
    /// reaches that member: a document, a file outside every member, and a
    /// Rust file another member compiles as a module.
    #[test]
    fn a_file_a_member_reads_reaches_it() {
        let reads: Vec<Read> = [
            ("sounds", "app"),
            ("docs/roadmap.md", "leaf"),
            ("crates/core/tests/support.rs", "leaf"),
            ("crates/core/tests", "core"),
        ]
        .map(|(path, package)| (path.to_owned(), package.to_owned()))
        .to_vec();
        let reach = reach(
            &workspace(),
            &reads,
            &[
                "crates/core/tests/support.rs",
                "docs/roadmap.md",
                "sounds/a.wav",
            ],
        );
        assert_eq!(
            reach.changed,
            BTreeMap::from([("core".to_owned(), files(&["crates/core/tests/support.rs"]))])
        );
        assert_eq!(
            reach.readers,
            BTreeMap::from([
                ("app".to_owned(), files(&["sounds/a.wav"])),
                (
                    "leaf".to_owned(),
                    files(&["crates/core/tests/support.rs", "docs/roadmap.md"])
                ),
            ])
        );
        assert_eq!(reach.documents, files(&["docs/roadmap.md"]));
        assert_eq!(reach.tested, set(&["core", "app", "leaf"]));
    }

    /// A member reads what its `#[path]` and `include` literals name from
    /// the file's folder, and what its other literals name from its own
    /// folder or the root when the repository holds it, but not its own
    /// folder or one holding it.
    #[test]
    fn a_member_reads_what_its_literals_name() {
        let source = r#"#[path = "../../core/tests/support.rs"] mod s; include!( "../gen.rs" ); const S: &str = "../../sounds"; #[path = "inner.rs"] mod i; const E: &str = "say \"quoted\""; const R: &str = include_str!("../../../docs/roadmap.md"); const B: &[u8] = include_bytes!("tone.wav");"#;
        assert_eq!(
            literals(source),
            [
                ("../../core/tests/support.rs", true),
                ("../gen.rs", true),
                ("../../sounds", false),
                ("inner.rs", true),
                (r#"say \"quoted\""#, false),
                ("../../../docs/roadmap.md", true),
                ("tone.wav", true),
            ]
        );
        let known = with_folders([
            "sounds/a.wav",
            "docs/parity/focus.md",
            "crates/app/tests/fixtures/a.json",
        ]);
        let sources = vec![
            ("crates/app/src/main.rs".to_owned(), source.to_owned()),
            (
                "crates/app/tests/t.rs".to_owned(),
                r#"root.join("../.."); root.join("."); name != ".."; root.join("docs/parity/"); "tests/fixtures"; "nothing/here"; "a.json""#.to_owned(),
            ),
        ];
        let read = |path: &str| (path.to_owned(), "app".to_owned());
        assert_eq!(
            reads_of("app", "crates/app", &sources, &known),
            [
                read("crates/app/gen.rs"),
                read("crates/app/src/inner.rs"),
                read("crates/app/src/tone.wav"),
                read("crates/app/tests/fixtures"),
                read("crates/core/tests/support.rs"),
                read("docs/parity"),
                read("docs/roadmap.md"),
                read("sounds"),
            ]
        );
        assert_eq!(resolve("crates/app", "../../.."), None);
        assert_eq!(
            with_folders(["a/b/c.txt", "a/d.txt"]),
            set(&["a", "a/b", "a/b/c.txt", "a/d.txt"])
        );
    }

    /// A program named as `<program>.exe`, alone or at the end of a path,
    /// must be declared, and a declared program must be another member's.
    #[test]
    fn a_member_declares_every_program_it_names_and_only_those() {
        let workspace = workspace();
        let source = |text: &str| vec![("f.rs".to_owned(), text.to_owned())];
        let sources = BTreeMap::from([
            ("matrix".to_owned(), source(r#"folder.join("mockapp.exe")"#)),
            (
                "core".to_owned(),
                source(r#"let a = "mockapp.exe"; let b = "mockapp";"#),
            ),
            (
                "leaf".to_owned(),
                source(r#"Command::new(format!(r"{dir}\mockapp.exe"));"#),
            ),
            (
                "gen".to_owned(),
                source(r#"format!("{}/mockapp.exe", dir)"#),
            ),
            ("app".to_owned(), source(r#"let own = "app.exe";"#)),
        ]);
        assert_eq!(
            undeclared_runs(&workspace, &sources),
            [
                "core names mockapp.exe, another package's program, but does not declare it in [package.metadata.verbatim] runs",
                "gen names mockapp.exe, another package's program, but does not declare it in [package.metadata.verbatim] runs",
                "leaf names mockapp.exe, another package's program, but does not declare it in [package.metadata.verbatim] runs",
            ]
        );
        let mut workspace = workspace;
        workspace
            .runs
            .insert("app".to_owned(), set(&["app", "nothing"]));
        assert_eq!(
            undeclared_runs(&workspace, &sources),
            [
                "app declares that it runs app, which is no other package's program",
                "app declares that it runs nothing, which is no other package's program",
                "core names mockapp.exe, another package's program, but does not declare it in [package.metadata.verbatim] runs",
                "gen names mockapp.exe, another package's program, but does not declare it in [package.metadata.verbatim] runs",
                "leaf names mockapp.exe, another package's program, but does not declare it in [package.metadata.verbatim] runs",
            ]
        );
    }
}
