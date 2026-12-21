//! The workspace's members, the folder of each, and what depends on each.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::tiers::Graph;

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

    /// Every program that a member of `packages` declares that its code
    /// runs, or that any member does for none.
    pub fn programs_run_by(&self, packages: Option<&BTreeSet<String>>) -> BTreeSet<String> {
        self.runs
            .iter()
            .filter(|(package, _)| packages.is_none_or(|packages| packages.contains(*package)))
            .flat_map(|(_, runs)| runs.iter().cloned())
            .collect()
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
pub(super) fn is_at_or_under(file: &str, dir: &str) -> bool {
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

#[cfg(test)]
mod tests {
    use crate::reach::tests::{reach, set, workspace};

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
}
