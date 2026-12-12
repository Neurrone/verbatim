//! What a change reaches, for `cargo xtask check`: the workspace packages
//! a branch's changed files belong to or are read by, and every workspace
//! package that depends on those, by an edge cargo knows or by running
//! their programs.
//!
//! Each changed file is placed in one of four classes ([`plan`]):
//!
//! - A build setting ([`WHOLE_RUN`]) or any manifest runs the whole of
//!   `ci`, because a member's features reach every package sharing the
//!   dependency they turn on, through cargo's feature unification, which
//!   no edge shows.
//! - A file in a member's folder that is not a document (its Rust source,
//!   build script, fixture, snapshot, recording, C++ source) reaches that
//!   member. xtask is a member like any other: its change reaches xtask,
//!   and the repository checks run as for every change.
//! - A file a member reads, wherever it lies, reaches that member: see
//!   [`reads`].
//! - A document ([`is_document`]) no member reads reaches no package:
//!   only the repository checks, the documents' among them, run. A
//!   document is read only where a literal names the document itself; a
//!   literal naming a folder of documents (xtask's `"books"`) starts a
//!   check's walk, and the repository checks run on every change.
//!
//! A file in none of them (no member holds or reads it, and it is no
//! document) runs the whole of `ci`, so no change goes unchecked
//! ([`Whole::Unplaced`]).
//!
//! A member reads a file when its Rust code names it, or a folder holding
//! it, in a string literal: a `#[path]`, `include!`, `include_str!` or
//! `include_bytes!` literal resolved from the source file's folder, as
//! rustc resolves it, and any other literal that resolves, from the
//! member's folder (where its tests and build script run, and what
//! `CARGO_MANIFEST_DIR` names) or from the workspace root, to a file or
//! folder of the repository other than the member's own folder and the
//! folders holding it, the root among them. A path built from the root
//! names each step in a literal (`root.join("sounds")`, `"docs/parity/"`),
//! so the scan sees it; a read of a folder holding the member
//! (`join("../..")`, the scenario walk's start) is followed by the
//! literals of what it reads below it. Limit: a path that no literal of
//! the reading member names (one read from another file, or put together
//! from parts none of which resolves) is not seen, and is left to `ci`.
//! Rule (Claude, 2026-12-10), because a whole run for every file but a
//! member's Rust source made every `check` of a change with a document
//! run everything.
//!
//! A package whose code starts another package's program, which no cargo
//! edge records, declares it in its manifest, `[package.metadata.verbatim]
//! runs = ["verbatim-synth-host"]`, with the program's binary target name; a reached
//! package reaches every package that runs one of its programs.
//! [`undeclared_runs`] holds the declarations to the code: a string
//! literal `<program>.exe` naming another package's program must be
//! declared, and every declaration must name one.
//!
//! The graph is `cargo metadata`'s with all features, read by
//! [`crate::tiers::Graph`]; development and build edges count, since a
//! package's tests build against its development dependencies.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::Value;

use crate::tiers::Graph;

/// The files and folders, from the workspace root, whose change reaches
/// every package: the workspace's manifest, lock file, toolchain and lint
/// and format settings, cargo's and nextest's settings, and the
/// workspace-hack crate, which every package depends on. A folder ends
/// with `/`.
pub const WHOLE_RUN: &[&str] = &[
    "Cargo.toml",
    "Cargo.lock",
    "rust-toolchain.toml",
    "clippy.toml",
    ".clippy.toml",
    "rustfmt.toml",
    ".rustfmt.toml",
    ".cargo/",
    ".config/",
    "crates/workspace-hack/",
];

/// The folders, from the workspace root, that hold documents and the
/// evidence they cite, which no package builds: the books, the agents'
/// documents and the experiments. A folder ends with `/`.
pub const DOCUMENTS: &[&str] = &["books/", "docs/", "experiments/"];

/// Whether `file`, from the workspace root, is a document: a Markdown file
/// anywhere, or any file in one of [`DOCUMENTS`].
pub fn is_document(file: &str) -> bool {
    Path::new(file)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
        || DOCUMENTS
            .iter()
            .any(|folder| is_at_or_under(file, folder.trim_end_matches('/')))
}

/// The workspace's packages as `check` needs them.
#[derive(Debug, Default)]
pub struct Workspace {
    /// Each member's folder from the workspace root, `/` between its
    /// parts, by name.
    pub dirs: BTreeMap<String, String>,
    /// Each member's members that depend on it directly, by any kind of
    /// edge, by name.
    pub dependents: BTreeMap<String, BTreeSet<String>>,
    /// Each member's programs, its binary targets' names, by member.
    pub programs: BTreeMap<String, BTreeSet<String>>,
    /// The programs each member declares that its code runs, by member.
    pub runs: BTreeMap<String, BTreeSet<String>>,
    /// The members with a library target, the only ones with doctests.
    pub libraries: BTreeSet<String>,
}

impl Workspace {
    /// The workspace in `cargo metadata`'s JSON.
    ///
    /// # Errors
    ///
    /// When the JSON is not `cargo metadata`'s, a member's manifest is
    /// outside the workspace root, or its `runs` is not a list of names.
    pub fn from_metadata(metadata: &Value) -> Result<Self, String> {
        let root = metadata["workspace_root"]
            .as_str()
            .ok_or("cargo metadata has no workspace root")?;
        let root = slashes(root);
        let graph = Graph::from_metadata(metadata)?;
        let mut workspace = Self::default();
        for package in metadata["packages"]
            .as_array()
            .ok_or("cargo metadata has no packages")?
        {
            let id = package["id"].as_str().ok_or("a package has no id")?;
            if !graph.packages.get(id).is_some_and(|(_, member)| *member) {
                continue;
            }
            let name = package["name"].as_str().ok_or("a package has no name")?;
            let manifest = package["manifest_path"]
                .as_str()
                .ok_or("a package has no manifest path")?;
            let manifest = slashes(manifest);
            let dir = manifest
                .strip_suffix("/Cargo.toml")
                .and_then(|dir| dir.strip_prefix(&root))
                .map(|dir| dir.trim_start_matches('/').to_owned())
                .ok_or_else(|| format!("{name}'s manifest {manifest} is not under {root}"))?;
            workspace.dirs.insert(name.to_owned(), dir);
            let programs: BTreeSet<String> = package["targets"]
                .as_array()
                .map_or(&[][..], Vec::as_slice)
                .iter()
                .filter(|target| {
                    target["kind"]
                        .as_array()
                        .is_some_and(|kinds| kinds.iter().any(|kind| kind == "bin"))
                })
                .filter_map(|target| target["name"].as_str().map(str::to_owned))
                .collect();
            workspace.programs.insert(name.to_owned(), programs);
            let library = package["targets"]
                .as_array()
                .map_or(&[][..], Vec::as_slice)
                .iter()
                .any(|target| {
                    target["kind"].as_array().is_some_and(|kinds| {
                        kinds.iter().any(|kind| {
                            ["lib", "rlib", "dylib", "proc-macro"]
                                .iter()
                                .any(|library| kind == library)
                        })
                    })
                });
            if library {
                workspace.libraries.insert(name.to_owned());
            }
            let runs = &package["metadata"]["verbatim"]["runs"];
            if !runs.is_null() {
                let runs = runs
                    .as_array()
                    .and_then(|runs| runs.iter().map(Value::as_str).collect::<Option<Vec<_>>>())
                    .ok_or_else(|| {
                        format!("{name}'s package.metadata.verbatim.runs is not a list of names")
                    })?;
                workspace.runs.insert(
                    name.to_owned(),
                    runs.into_iter().map(str::to_owned).collect(),
                );
            }
        }
        let member_name = |id: &str| {
            graph
                .packages
                .get(id)
                .filter(|(_, member)| *member)
                .map(|(name, _)| name.clone())
        };
        for (id, deps) in graph.edges.iter().chain(&graph.dev_edges) {
            let Some(dependent) = member_name(id) else {
                continue;
            };
            for dep in deps.iter().filter_map(|dep| member_name(dep)) {
                workspace
                    .dependents
                    .entry(dep)
                    .or_default()
                    .insert(dependent.clone());
            }
        }
        Ok(workspace)
    }

    /// The member whose folder holds `file`, a path from the workspace
    /// root with `/` between its parts: the deepest, when members nest.
    pub fn package_of(&self, file: &str) -> Option<&str> {
        self.dirs
            .iter()
            .filter(|(_, dir)| is_at_or_under(file, dir))
            .max_by_key(|(_, dir)| dir.len())
            .map(|(name, _)| name.as_str())
    }

    /// `seeds`, every member that depends on one of them, and every member
    /// that runs a program of one of them, closed over both.
    pub fn reached(&self, seeds: &BTreeSet<String>) -> BTreeSet<String> {
        let mut reached = seeds.clone();
        let mut pending: Vec<String> = seeds.iter().cloned().collect();
        while let Some(package) = pending.pop() {
            let programs = self.programs.get(&package);
            let runners = self
                .runs
                .iter()
                .filter(|(_, runs)| programs.is_some_and(|programs| !programs.is_disjoint(runs)));
            let next: Vec<&String> = self
                .dependents
                .get(&package)
                .into_iter()
                .flatten()
                .chain(runners.map(|(runner, _)| runner))
                .collect();
            for package in next {
                if reached.insert(package.clone()) {
                    pending.push(package.clone());
                }
            }
        }
        reached
    }
}

/// Whether `file` is `dir` or inside it; every file is inside the root,
/// the empty `dir`.
fn is_at_or_under(file: &str, dir: &str) -> bool {
    dir.is_empty()
        || file == dir
        || file
            .strip_prefix(dir)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// `path` with `\` turned to `/`.
fn slashes(path: &str) -> String {
    path.replace('\\', "/")
}

/// Why a change runs the whole of `ci`.
#[derive(Debug, PartialEq, Eq)]
pub enum Whole {
    /// A build setting, one of [`WHOLE_RUN`] or any manifest, changed.
    Setting(String),
    /// A file no member holds or reads, and that is no document, changed.
    Unplaced(String),
}

/// What `check` runs for a set of changed files.
#[derive(Debug, PartialEq, Eq)]
pub enum Plan {
    /// Everything, because of these changed files.
    Whole { because: Vec<Whole> },
    /// The repository checks, and `ci`'s cargo steps over the reached
    /// packages alone, none when it reaches none.
    Reached(Reach),
}

/// The packages a change reaches, and why.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Reach {
    /// Each package holding a changed file that is not a document, with
    /// those files.
    pub changed: BTreeMap<String, Vec<String>>,
    /// Each package reading a changed file it does not hold, with those
    /// files.
    pub readers: BTreeMap<String, Vec<String>>,
    /// The changed documents, which reach a package only when one reads
    /// them.
    pub documents: Vec<String>,
    /// The packages in `changed` and `readers`, and every member that
    /// depends on one of them or runs one of their programs.
    pub reached: BTreeSet<String>,
}

/// A file or folder a package reads, from the workspace root, and the
/// package.
pub type Read = (String, String);

/// The plan for `changed`, paths from the workspace root with `/` between
/// their parts, given the files and folders each package reads, `reads`.
pub fn plan(workspace: &Workspace, reads: &[Read], changed: &[String]) -> Plan {
    let mut because = Vec::new();
    let mut reach = Reach::default();
    for file in changed {
        // Any manifest: a member's features reach every package that
        // shares the dependency they turn on, through cargo's feature
        // unification over the workspace, which no edge shows.
        let manifest = file == "Cargo.toml" || file.ends_with("/Cargo.toml");
        let setting = manifest
            || WHOLE_RUN.iter().any(|entry| match entry.strip_suffix('/') {
                Some(dir) => is_at_or_under(file, dir),
                None => file.as_str() == *entry,
            });
        if setting {
            because.push(Whole::Setting(file.clone()));
            continue;
        }
        let document = is_document(file);
        let holder = workspace.package_of(file).filter(|_| !document);
        if let Some(package) = holder {
            reach
                .changed
                .entry(package.to_owned())
                .or_default()
                .push(file.clone());
        }
        let mut read = false;
        for (path, reader) in reads {
            // A document is read only where a literal names it: a folder
            // of documents named is the start of a check's walk, and the
            // repository checks run on every change.
            let names = if document {
                file == path
            } else {
                is_at_or_under(file, path)
            };
            if names {
                read = true;
                if holder != Some(reader.as_str()) {
                    let files = reach.readers.entry(reader.clone()).or_default();
                    if files.last() != Some(file) {
                        files.push(file.clone());
                    }
                }
            }
        }
        if document {
            reach.documents.push(file.clone());
        } else if holder.is_none() && !read {
            because.push(Whole::Unplaced(file.clone()));
        }
    }
    if !because.is_empty() {
        return Plan::Whole { because };
    }
    let seeds: BTreeSet<String> = reach
        .changed
        .keys()
        .chain(reach.readers.keys())
        .cloned()
        .collect();
    reach.reached = workspace.reached(&seeds);
    Plan::Reached(reach)
}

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
/// member's `runs` matches the programs its code names.
///
/// # Errors
///
/// Each contradiction, or why the workspace could not be read.
pub fn check_runs(root: &Path, metadata: &Value) -> Result<(), String> {
    let workspace = Workspace::from_metadata(metadata)?;
    let problems = undeclared_runs(&workspace, &sources(root, &workspace)?);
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

    /// A small workspace's metadata: `model`; `core` on it; `app` on
    /// `core`, with a program; `tool` with a development edge to `model`;
    /// `gen` with a build edge to `leaf`; `mock`, a program alone; `matrix`,
    /// which runs `mock` and depends on nothing; `xtask`, in the root's
    /// `xtask` folder, a program on `model`; and a third-party `serde` that
    /// `model` uses.
    fn fixture() -> Value {
        let id = |name: &str| format!("path+file:///w/crates/{name}#0.1.0");
        let member = |name: &str, targets: &[(&str, &str)], runs: Option<&[&str]>| {
            let mut package = serde_json::json!({
                "id": id(name),
                "name": name,
                "manifest_path": if name == "xtask" {
                    "C:\\w\\xtask\\Cargo.toml".to_owned()
                } else {
                    format!("C:\\w\\crates\\{name}\\Cargo.toml")
                },
                "targets": targets.iter().map(|(kind, target)| serde_json::json!({"kind": [kind], "name": target})).collect::<Vec<_>>(),
                "metadata": null,
            });
            if let Some(runs) = runs {
                package["metadata"] = serde_json::json!({"verbatim": {"runs": runs}});
            }
            package
        };
        let dep = |name: &str, kind: Option<&str>| serde_json::json!({"pkg": id(name), "dep_kinds": [{"kind": kind, "target": null}]});
        let members = [
            "model", "core", "app", "tool", "leaf", "gen", "mock", "matrix", "xtask",
        ]
        .map(id);
        serde_json::json!({
            "workspace_root": "C:\\w",
            "workspace_members": members,
            "packages": [
                member("model", &[("lib", "model")], None),
                member("core", &[("lib", "core"), ("test", "t")], None),
                member("app", &[("bin", "app")], None),
                member("tool", &[("bin", "tool")], None),
                member("leaf", &[("lib", "leaf")], None),
                member("gen", &[("lib", "gen")], None),
                member("mock", &[("bin", "mockapp")], None),
                member("matrix", &[("lib", "matrix")], Some(&["mockapp"])),
                member("xtask", &[("bin", "xtask")], None),
                {"id": "registry#serde@1", "name": "serde", "manifest_path": "C:\\cargo\\serde\\Cargo.toml", "targets": []},
            ],
            "resolve": {"nodes": [
                {"id": id("model"), "deps": [{"pkg": "registry#serde@1", "dep_kinds": [{"kind": null}]}]},
                {"id": id("core"), "deps": [dep("model", None)]},
                {"id": id("app"), "deps": [dep("core", None)]},
                {"id": id("tool"), "deps": [dep("model", Some("dev"))]},
                {"id": id("leaf"), "deps": []},
                {"id": id("gen"), "deps": [dep("leaf", Some("build"))]},
                {"id": id("mock"), "deps": []},
                {"id": id("matrix"), "deps": []},
                {"id": id("xtask"), "deps": [dep("model", None)]},
                {"id": "registry#serde@1", "deps": []},
            ]},
        })
    }

    fn workspace() -> Workspace {
        Workspace::from_metadata(&fixture()).expect("the fixture is metadata")
    }

    fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    fn files(paths: &[&str]) -> Vec<String> {
        paths.iter().map(|path| (*path).to_owned()).collect()
    }

    fn reach(workspace: &Workspace, reads: &[Read], changed: &[&str]) -> Reach {
        match plan(workspace, reads, &files(changed)) {
            Plan::Reached(reach) => reach,
            whole @ Plan::Whole { .. } => panic!("{changed:?} ran everything: {whole:?}"),
        }
    }

    /// A file belongs to the member whose folder holds it, not to one whose
    /// name merely begins its folder's, and a file in no member's folder
    /// to none.
    #[test]
    fn a_file_belongs_to_the_member_whose_folder_holds_it() {
        let mut workspace = workspace();
        workspace
            .dirs
            .insert("core-rewrite".to_owned(), "crates/core-rewrite".to_owned());
        workspace
            .dirs
            .insert("nested".to_owned(), "crates/core/nested".to_owned());
        assert_eq!(workspace.package_of("crates/core/src/lib.rs"), Some("core"));
        assert_eq!(workspace.package_of("crates/core/Cargo.toml"), Some("core"));
        assert_eq!(
            workspace.package_of("crates/core-rewrite/src/lib.rs"),
            Some("core-rewrite")
        );
        assert_eq!(
            workspace.package_of("crates/core/nested/src/lib.rs"),
            Some("nested")
        );
        assert_eq!(workspace.package_of("crates/core-old/src/lib.rs"), None);
        assert_eq!(workspace.package_of("docs/roadmap.md"), None);
        assert_eq!(workspace.package_of("crates"), None);
    }

    /// A member's dependents are reached through every member between, and
    /// through development and build edges; nothing it depends on is, nor
    /// a third-party package.
    #[test]
    fn the_reached_set_is_the_seeds_and_their_dependents_by_any_edge() {
        let workspace = workspace();
        assert_eq!(
            workspace.reached(&set(&["model"])),
            set(&["model", "core", "app", "tool", "xtask"])
        );
        assert_eq!(workspace.reached(&set(&["core"])), set(&["core", "app"]));
        assert_eq!(workspace.reached(&set(&["leaf"])), set(&["leaf", "gen"]));
        assert_eq!(workspace.reached(&set(&[])), set(&[]));
    }

    /// A change to a program reaches the members that declare they run it,
    /// though no cargo edge joins them (the reviewer's api-matrix case).
    #[test]
    fn a_program_reaches_the_members_that_run_it() {
        let workspace = workspace();
        assert_eq!(
            reach(&workspace, &[], &["crates/mock/src/main.rs"]).reached,
            set(&["mock", "matrix"])
        );
    }

    /// Only the members' manifests are read, and from the workspace root.
    #[test]
    fn a_members_folder_is_its_manifests_from_the_root() {
        let workspace = workspace();
        assert_eq!(workspace.dirs["core"], "crates/core");
        assert!(!workspace.dirs.contains_key("serde"));
        assert_eq!(workspace.programs["mock"], set(&["mockapp"]));
    }

    /// A change to a build setting, any manifest among them xtask's, or to
    /// a file no member holds or reads that is no document, runs
    /// everything, beside a change that alone would reach one package.
    #[test]
    fn a_build_setting_or_an_unplaced_file_runs_everything() {
        let workspace = workspace();
        for setting in [
            "Cargo.lock",
            "Cargo.toml",
            ".config/nextest.toml",
            "crates/workspace-hack/Cargo.toml",
            "crates/leaf/Cargo.toml",
            "xtask/Cargo.toml",
        ] {
            assert_eq!(
                plan(
                    &workspace,
                    &[],
                    &files(&[setting, "crates/leaf/src/lib.rs"])
                ),
                Plan::Whole {
                    because: vec![Whole::Setting(setting.to_owned())]
                },
                "{setting}"
            );
        }
        for unplaced in [
            "LICENSE",
            ".github/workflows/ci.yml",
            "build-support/source_commit.rs",
            "sounds/a.wav",
        ] {
            assert_eq!(
                plan(
                    &workspace,
                    &[],
                    &files(&[unplaced, "crates/leaf/src/lib.rs"])
                ),
                Plan::Whole {
                    because: vec![Whole::Unplaced(unplaced.to_owned())]
                },
                "{unplaced}"
            );
        }
    }

    /// A document no member reads, Markdown anywhere or any file of the
    /// books, the agents' documents or the experiments, reaches no package,
    /// nor does one a member reads only through a folder holding it, the
    /// start of a check's walk.
    #[test]
    fn a_document_no_member_reads_reaches_no_package() {
        let walks: Vec<Read> = ["books", "docs", "experiments", "crates", "xtask"]
            .map(|folder| (folder.to_owned(), "xtask".to_owned()))
            .to_vec();
        let documents = [
            "CLAUDE.md",
            "books/dev/src/reference/crates/xtask.md",
            "books/dev/book.toml",
            "crates/core/README.md",
            "docs/parity/focus.md",
            "experiments/a-study/main.rs",
            "experiments/a-study/runs/log.txt",
            "xtask/README.md",
        ];
        assert_eq!(
            reach(&workspace(), &walks, &documents),
            Reach {
                documents: files(&documents),
                ..Reach::default()
            }
        );
    }

    /// A change to xtask reaches xtask alone, which no member depends on,
    /// while a change to a member xtask uses reaches xtask too.
    #[test]
    fn a_change_to_xtask_reaches_xtask_alone() {
        let workspace = workspace();
        let xtask = reach(
            &workspace,
            &[],
            &["xtask/src/reach.rs", "xtask/e2e-durations.txt"],
        );
        assert_eq!(
            xtask.changed,
            BTreeMap::from([(
                "xtask".to_owned(),
                files(&["xtask/src/reach.rs", "xtask/e2e-durations.txt"])
            )])
        );
        assert_eq!(xtask.reached, set(&["xtask"]));
        assert_eq!(
            reach(&workspace, &[], &["crates/model/src/lib.rs"]).reached,
            set(&["model", "core", "app", "tool", "xtask"])
        );
    }

    /// Any file in a member's folder but a document, its fixtures, worlds,
    /// scenarios, snapshots and C++ sources, reaches the member and its
    /// dependents, as its Rust source does.
    #[test]
    fn a_members_file_that_is_no_document_reaches_it_and_its_dependents() {
        let changed = [
            "crates/core/build.rs",
            "crates/core/src/features/focus/scenarios/a.scenario",
            "crates/core/src/features/focus/scenarios/snapshot.txt",
            "crates/core/src/native/window.cpp",
            "crates/core/tests/worlds/a.jsonl",
        ];
        let reach = reach(&workspace(), &[], &changed);
        assert_eq!(
            reach.changed,
            BTreeMap::from([("core".to_owned(), files(&changed))])
        );
        assert_eq!(reach.reached, set(&["core", "app"]));
    }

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
        assert_eq!(reach.reached, set(&["core", "app", "leaf", "gen"]));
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
