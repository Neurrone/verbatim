//! What a change reaches, for `cargo xtask check`: the workspace packages
//! a branch's changed files belong to or are read by, and every workspace
//! package that depends on those, by any kind of edge.
//!
//! A changed file belongs to the package whose folder holds it, the
//! deepest when packages nest. A package's source reads a file outside its
//! own folder when one of its string literals is a relative path that
//! leaves the folder (`"../../sounds"`, a world under another crate's
//! `src`, a `#[path]` module of `build-support`) and names something that
//! exists, resolved from the source file's folder or from the package's;
//! a changed file at or under that path reaches the reading package too. A
//! path built in pieces (`join("..")`) is not seen, which `cargo xtask ci`,
//! the full run, covers. A change to the workspace's own build settings
//! ([`WHOLE_RUN`]) reaches everything, so `check` runs the whole of `ci`.
//!
//! The graph is `cargo metadata`'s with all features, read by
//! [`crate::tiers::Graph`]; development edges count, since a package's
//! tests build against its development dependencies.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::Value;

use crate::tiers::Graph;

/// The files and folders, from the workspace root, whose change reaches
/// every package: the workspace's manifest, lock file, toolchain and lint
/// and format settings, cargo's and nextest's settings, xtask, which runs
/// the checks, and the workspace-hack crate, which every package depends
/// on. A folder ends with `/`.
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
    "xtask/",
    "crates/workspace-hack/",
];

/// The workspace's packages as `check` needs them.
#[derive(Debug, Default)]
pub struct Workspace {
    /// Each member's folder from the workspace root, `/` between its
    /// parts, by name.
    pub dirs: BTreeMap<String, String>,
    /// The members with a library target, the only ones with doctests.
    pub libraries: BTreeSet<String>,
    /// Each member's members that depend on it directly, by any kind of
    /// edge, by name.
    pub dependents: BTreeMap<String, BTreeSet<String>>,
}

impl Workspace {
    /// The workspace in `cargo metadata`'s JSON.
    ///
    /// # Errors
    ///
    /// When the JSON is not `cargo metadata`'s, or a member's manifest is
    /// outside the workspace root.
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
            let targets = package["targets"].as_array().map_or(&[][..], Vec::as_slice);
            if targets.iter().any(|target| {
                target["kind"]
                    .as_array()
                    .is_some_and(|kinds| kinds.iter().any(|kind| kind == "lib"))
            }) {
                workspace.libraries.insert(name.to_owned());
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

    /// `seeds` and every member that depends on one of them, directly or
    /// through other members.
    pub fn reached(&self, seeds: &BTreeSet<String>) -> BTreeSet<String> {
        let mut reached = seeds.clone();
        let mut pending: Vec<&str> = seeds.iter().map(String::as_str).collect();
        while let Some(package) = pending.pop() {
            for dependent in self.dependents.get(package).into_iter().flatten() {
                if reached.insert(dependent.clone()) {
                    pending.push(dependent);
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

/// What `check` runs for a set of changed files.
#[derive(Debug, PartialEq, Eq)]
pub enum Plan {
    /// Everything, because of these changed files, each one of
    /// [`WHOLE_RUN`].
    Whole { because: Vec<String> },
    /// The reached packages alone.
    Reached(Reach),
}

/// The packages a change reaches, and why.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Reach {
    /// Each package holding a changed file, with those files.
    pub changed: BTreeMap<String, Vec<String>>,
    /// Each package whose source reads a changed file outside its own
    /// folder, with those files.
    pub readers: BTreeMap<String, Vec<String>>,
    /// The changed files no package holds or reads.
    pub unread: Vec<String>,
    /// The packages in `changed` and `readers`, and every member that
    /// depends on one of them.
    pub reached: BTreeSet<String>,
}

/// A package's source reading a path outside its own folder: the path from
/// the workspace root, and the package.
pub type Read = (String, String);

/// The plan for `changed`, paths from the workspace root with `/` between
/// their parts, given the packages' outside reads `reads`.
pub fn plan(workspace: &Workspace, reads: &[Read], changed: &[String]) -> Plan {
    let because: Vec<String> = changed
        .iter()
        .filter(|file| {
            WHOLE_RUN.iter().any(|entry| match entry.strip_suffix('/') {
                Some(dir) => is_at_or_under(file, dir),
                None => file.as_str() == *entry,
            })
        })
        .cloned()
        .collect();
    if !because.is_empty() {
        return Plan::Whole { because };
    }
    let mut reach = Reach::default();
    for file in changed {
        let holder = workspace.package_of(file);
        if let Some(package) = holder {
            reach
                .changed
                .entry(package.to_owned())
                .or_default()
                .push(file.clone());
        }
        let mut read = false;
        for (path, reader) in reads {
            if is_at_or_under(file, path) && holder != Some(reader.as_str()) {
                read = true;
                let files = reach.readers.entry(reader.clone()).or_default();
                if !files.contains(file) {
                    files.push(file.clone());
                }
            }
        }
        if holder.is_none() && !read {
            reach.unread.push(file.clone());
        }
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

/// What a relative path in source is resolved from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Base {
    /// The source file's folder: a `#[path]` module, or an `include!`,
    /// `include_str!` or `include_bytes!`.
    File,
    /// The package's folder, which cargo runs tests and build scripts in
    /// and which `CARGO_MANIFEST_DIR` names.
    Package,
}

/// The relative paths in `source`'s string literals, each with what it is
/// resolved from: each literal, between unescaped double quotes, that
/// contains `../`, with a leading `/` (as in
/// `concat!(env!("CARGO_MANIFEST_DIR"), "/../x")`) dropped.
pub fn relative_literals(source: &str) -> Vec<(&str, Base)> {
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
        let literal = &after[..end];
        if literal.contains("../") {
            let before: String = source[..source.len() - rest.len() + start]
                .chars()
                .rev()
                .take(32)
                .filter(|character| !character.is_whitespace())
                .collect::<Vec<char>>()
                .into_iter()
                .rev()
                .collect();
            let base = if ["#[path=", "include!(", "include_str!(", "include_bytes!("]
                .iter()
                .any(|opening| before.ends_with(opening))
            {
                Base::File
            } else {
                Base::Package
            };
            literals.push((literal.trim_start_matches('/'), base));
        }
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

/// The outside reads of one package, `package` in the folder `dir`, from
/// its source files `sources`, each its path from the workspace root and
/// its text: each relative literal resolved from its [`Base`], kept where
/// `exists` says the result exists, is not the root and lies outside
/// `dir`.
pub fn reads_of(
    package: &str,
    dir: &str,
    sources: &[(String, String)],
    exists: &dyn Fn(&str) -> bool,
) -> Vec<Read> {
    let mut reads = BTreeSet::new();
    for (path, text) in sources {
        let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
        for (literal, base) in relative_literals(text) {
            let base = match base {
                Base::File => folder,
                Base::Package => dir,
            };
            if let Some(target) = resolve(base, literal)
                && !target.is_empty()
                && !is_at_or_under(&target, dir)
                && exists(&target)
            {
                reads.insert((target, package.to_owned()));
            }
        }
    }
    reads.into_iter().collect()
}

/// The outside reads of every member of `workspace` under `root`, from the
/// `.rs` files in its folder, a nested member's left to it.
///
/// # Errors
///
/// When a folder or a source file cannot be read.
pub fn reads(root: &Path, workspace: &Workspace) -> Result<Vec<Read>, String> {
    let mut all = Vec::new();
    for (package, dir) in &workspace.dirs {
        let mut sources = Vec::new();
        collect_sources(root, dir, workspace, package, &mut sources)?;
        let exists = |path: &str| root.join(path).exists();
        all.extend(reads_of(package, dir, &sources, &exists));
    }
    Ok(all)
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

    /// A small workspace's metadata: `model`, `core` on it, `app` on
    /// `core`, `tool` with a development edge to `model`, `leaf` alone, and
    /// a third-party `serde` that `model` uses.
    fn fixture() -> Value {
        let id = |name: &str| format!("path+file:///w/crates/{name}#0.1.0");
        let member = |name: &str, kinds: &[&str]| {
            serde_json::json!({
                "id": id(name),
                "name": name,
                "manifest_path": format!("C:\\w\\crates\\{name}\\Cargo.toml"),
                "targets": kinds.iter().map(|kind| serde_json::json!({"kind": [kind]})).collect::<Vec<_>>(),
            })
        };
        let dep = |name: &str, kind: Option<&str>| serde_json::json!({"pkg": id(name), "dep_kinds": [{"kind": kind, "target": null}]});
        let members = ["model", "core", "app", "tool", "leaf"].map(id);
        serde_json::json!({
            "workspace_root": "C:\\w",
            "workspace_members": members,
            "packages": [
                member("model", &["lib"]),
                member("core", &["lib", "test"]),
                member("app", &["bin"]),
                member("tool", &["bin"]),
                member("leaf", &["lib"]),
                {"id": "registry#serde@1", "name": "serde", "manifest_path": "C:\\cargo\\serde\\Cargo.toml", "targets": []},
            ],
            "resolve": {"nodes": [
                {"id": id("model"), "deps": [{"pkg": "registry#serde@1", "dep_kinds": [{"kind": null}]}]},
                {"id": id("core"), "deps": [dep("model", None)]},
                {"id": id("app"), "deps": [dep("core", None)]},
                {"id": id("tool"), "deps": [dep("model", Some("dev"))]},
                {"id": id("leaf"), "deps": []},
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

    /// A member's dependents are reached through every member between,
    /// and through development edges; nothing it depends on is, nor a
    /// third-party package.
    #[test]
    fn the_reached_set_is_the_seeds_and_their_dependents_by_any_edge() {
        let workspace = workspace();
        assert_eq!(
            workspace.reached(&set(&["model"])),
            set(&["model", "core", "app", "tool"])
        );
        assert_eq!(workspace.reached(&set(&["core"])), set(&["core", "app"]));
        assert_eq!(workspace.reached(&set(&["leaf"])), set(&["leaf"]));
        assert_eq!(workspace.reached(&set(&[])), set(&[]));
        assert_eq!(workspace.libraries, set(&["model", "core", "leaf"]));
    }

    /// Only the members' manifests are read, and from the workspace root.
    #[test]
    fn a_members_folder_is_its_manifests_from_the_root() {
        let workspace = workspace();
        assert_eq!(workspace.dirs["core"], "crates/core");
        assert!(!workspace.dirs.contains_key("serde"));
    }

    /// A change to a build setting runs everything; any other change runs
    /// the packages holding or reading it and their dependents.
    #[test]
    fn a_build_setting_runs_everything_and_a_crate_its_dependents() {
        let workspace = workspace();
        for setting in [
            "Cargo.lock",
            "Cargo.toml",
            ".config/nextest.toml",
            "xtask/src/main.rs",
            "crates/workspace-hack/Cargo.toml",
        ] {
            assert_eq!(
                plan(
                    &workspace,
                    &[],
                    &files(&[setting, "crates/leaf/src/lib.rs"])
                ),
                Plan::Whole {
                    because: files(&[setting])
                },
                "{setting}"
            );
        }
        let reads = vec![
            ("sounds".to_owned(), "leaf".to_owned()),
            ("crates/core/worlds".to_owned(), "tool".to_owned()),
            ("crates/core/worlds/a.jsonl".to_owned(), "core".to_owned()),
        ];
        let Plan::Reached(reach) = plan(
            &workspace,
            &reads,
            &files(&[
                "crates/core/Cargo.toml",
                "crates/core/worlds/a.jsonl",
                "sounds/start.wav",
                "docs/roadmap.md",
                "crates/xtask-like/src/lib.rs",
            ]),
        ) else {
            panic!("no build setting changed");
        };
        assert_eq!(
            reach.changed,
            BTreeMap::from([(
                "core".to_owned(),
                files(&["crates/core/Cargo.toml", "crates/core/worlds/a.jsonl"])
            )])
        );
        assert_eq!(
            reach.readers,
            BTreeMap::from([
                ("leaf".to_owned(), files(&["sounds/start.wav"])),
                ("tool".to_owned(), files(&["crates/core/worlds/a.jsonl"])),
            ])
        );
        assert_eq!(
            reach.unread,
            files(&["docs/roadmap.md", "crates/xtask-like/src/lib.rs"])
        );
        assert_eq!(reach.reached, set(&["core", "app", "tool", "leaf"]));
    }

    /// Literals with `../` are found, escapes and other literals skipped,
    /// and resolved within the root only.
    #[test]
    fn relative_literals_are_found_and_resolved() {
        let source = r#"let a = "../../sounds"; let b = "plain"; let c = "say \"../x\" then"; let d = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/roadmap.md"); #[path = "../t/s.rs"] mod s; const W: &[u8] = include_bytes!( "../w.wav" );"#;
        assert_eq!(
            relative_literals(source),
            [
                ("../../sounds", Base::Package),
                (r#"say \"../x\" then"#, Base::Package),
                ("../../docs/roadmap.md", Base::Package),
                ("../t/s.rs", Base::File),
                ("../w.wav", Base::File),
            ]
        );
        assert_eq!(
            resolve("crates/app", "../../sounds"),
            Some("sounds".to_owned())
        );
        assert_eq!(
            resolve("crates/app/src", "../../core/./worlds"),
            Some("crates/core/worlds".to_owned())
        );
        assert_eq!(resolve("crates/app", "../../.."), None);
    }

    /// A read is kept only when it leaves the package's folder, is not the
    /// root, and exists, resolved from its own base: a `#[path]` module's
    /// from the file's folder, a runtime path's from the package's.
    #[test]
    fn a_packages_outside_reads_exist_and_leave_its_folder() {
        let sources = vec![
            (
                "crates/app/src/main.rs".to_owned(),
                r#"#[path = "../../core/tests/support.rs"] mod s; const S: &str = "../../sounds"; const O: &str = "../app/README.md"; const R: &str = "../.."; const M: &str = "../../missing"; const F: &str = "../../crates/core/x";"#
                    .to_owned(),
            ),
        ];
        let existing = [
            "crates/core/tests/support.rs",
            "sounds",
            "crates/app/README.md",
            "crates",
            "crates/core/x",
            "core/x",
            "",
        ];
        let exists = |path: &str| existing.contains(&path);
        assert_eq!(
            reads_of("app", "crates/app", &sources, &exists),
            vec![
                ("crates/core/tests/support.rs".to_owned(), "app".to_owned()),
                ("crates/core/x".to_owned(), "app".to_owned()),
                ("sounds".to_owned(), "app".to_owned()),
            ]
        );
    }
}
