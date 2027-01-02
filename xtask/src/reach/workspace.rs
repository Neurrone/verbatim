//! The workspace's members, the folder of each, and what the replay
//! program is built from.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::tiers::{Graph, TIERS, Tier, tier_of};

/// The package of the program that replays the scenarios' recordings.
pub const REPLAY: &str = "verbatim-scenario-replay";

/// The workspace's packages as `check` needs them.
#[derive(Debug, Default)]
pub struct Workspace {
    /// Each member's folder from the workspace root, `/` between its
    /// parts, by name.
    pub dirs: BTreeMap<String, String>,
    /// Each member's programs, its binary targets' names, by member.
    pub programs: BTreeMap<String, BTreeSet<String>>,
    /// The programs each member declares that its code runs, by member.
    pub runs: BTreeMap<String, BTreeSet<String>>,
    /// The members with a library target, the only ones with doctests.
    pub libraries: BTreeSet<String>,
    /// The members that [`REPLAY`]'s program is built from, itself among
    /// them, by normal and build edges.
    pub replayed: BTreeSet<String>,
    /// The members that each member's tests use: those that it, what its tests
    /// depend on, and the programs it runs are built from.
    pub uses: BTreeMap<String, BTreeSet<String>>,
}

impl Workspace {
    /// The members that Verbatim's programs are, each one with a program that is no
    /// tool's, and Core, whose library the replay runs.
    #[must_use]
    pub fn products(&self) -> BTreeSet<String> {
        let mut products = BTreeSet::from(["verbatim-core".to_owned()]);
        products.extend(self.programs.iter().filter_map(|(package, programs)| {
            let product = !programs.is_empty() && tier_of(TIERS, package) != Some(Tier::Tool);
            product.then(|| package.clone())
        }));
        products
    }

    /// The workspace in `cargo metadata`'s JSON.
    ///
    /// # Errors
    ///
    /// When the JSON is not `cargo metadata`'s, a member's manifest is
    /// outside the workspace root, its `runs` is not a list of names, or no
    /// member is [`REPLAY`].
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
        let none = BTreeSet::new();
        let members = || graph.packages.iter().filter(|(_, (_, member))| *member);
        let (replay, _) = members()
            .find(|(_, (name, _))| name == REPLAY)
            .ok_or_else(|| format!("the workspace has no {REPLAY}"))?;
        let below = graph.reached(replay);
        workspace.replayed = members()
            .filter(|(id, _)| *id == replay || below.contains_key(*id))
            .map(|(_, (name, _))| name.clone())
            .collect();
        workspace.uses = members()
            .map(|(id, (name, _))| {
                let owners = workspace.packages_of(workspace.runs.get(name).unwrap_or(&none));
                let run = members().filter(|(_, (owner, _))| owners.contains(owner));
                let tests = graph.dev_edges.get(id).into_iter().flatten();
                let mut ids: BTreeSet<&String> = run.map(|(id, _)| id).chain(tests).collect();
                let below = ids.iter().copied().chain([id]);
                let below: Vec<_> = below.map(|from| graph.reached(from)).collect();
                ids.extend(below.iter().flat_map(BTreeMap::keys));
                let used = members().filter(|(id, _)| ids.contains(id));
                let used = used.map(|(_, (name, _))| name.clone()).collect();
                (name.clone(), used)
            })
            .collect();
        Ok(workspace)
    }

    /// The members whose tests use one of `packages`, those among them aside.
    pub fn users_of(&self, packages: &BTreeSet<String>) -> BTreeSet<String> {
        let users = self
            .uses
            .iter()
            .filter(|(user, used)| !packages.contains(*user) && !used.is_disjoint(packages));
        users.map(|(user, _)| user.clone()).collect()
    }

    /// Every program that a member of `packages` declares that its code
    /// runs, or that any member does for none, with each such member's own, which
    /// its tests run beside them.
    pub fn programs_run_by(&self, packages: Option<&BTreeSet<String>>) -> BTreeSet<String> {
        self.runs
            .iter()
            .filter(|(package, _)| packages.is_none_or(|packages| packages.contains(*package)))
            .flat_map(|(package, runs)| {
                runs.iter()
                    .chain(self.programs.get(package).into_iter().flatten())
            })
            .cloned()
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

    /// Whether the folder `path` holds a member's whole folder, as `crates`
    /// does.
    pub fn holds_members(&self, path: &str) -> bool {
        self.dirs
            .values()
            .any(|dir| dir != path && is_at_or_under(dir, path))
    }

    /// The members holding `programs`, as `--package` names them.
    pub fn packages_of(&self, programs: &BTreeSet<String>) -> BTreeSet<String> {
        self.programs
            .iter()
            .filter(|(_, own)| !own.is_disjoint(programs))
            .map(|(package, _)| package.clone())
            .collect()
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
    use super::{REPLAY, Workspace};
    use crate::reach::tests::{set, workspace};

    /// A crate with a program is a product's, one in no tier yet among them; a tool's
    /// and a library are not.
    #[test]
    fn a_new_program_is_a_products_and_a_tools_is_not() {
        let owns = |package: &str, programs: &[&str]| (package.to_owned(), set(programs));
        let workspace = Workspace {
            programs: [
                owns("new", &["new"]),
                owns("mockapp", &["mockapp"]),
                owns("verbatim-uia", &[]),
            ]
            .into(),
            ..Workspace::default()
        };
        assert_eq!(workspace.products(), set(&["new", "verbatim-core"]));
    }

    /// A member's tests use what it is built from at any depth, what only they
    /// depend on, and the programs they run.
    #[test]
    fn a_package_has_the_users_that_build_test_with_or_run_it() {
        let users = |package: &str| workspace().users_of(&set(&[package]));
        assert_eq!(
            users("model"),
            set(&["core", "app", "tool", "xtask", REPLAY])
        );
        assert_eq!(users("leaf"), set(&[REPLAY]));
        assert_eq!(users("mock"), set(&["matrix"]));
        assert_eq!(users("app"), set(&[]));
    }

    /// A file belongs to the member whose folder holds it, not to one whose
    /// name merely begins its folder's, and a file in no member's folder
    /// to none.
    #[test]
    fn a_file_belongs_to_the_member_whose_folder_holds_it() {
        let mut workspace = workspace();
        workspace
            .dirs
            .insert("core-shell".to_owned(), "crates/core-shell".to_owned());
        workspace
            .dirs
            .insert("nested".to_owned(), "crates/core/nested".to_owned());
        assert_eq!(workspace.package_of("crates/core/src/lib.rs"), Some("core"));
        assert_eq!(workspace.package_of("crates/core/Cargo.toml"), Some("core"));
        assert_eq!(
            workspace.package_of("crates/core-shell/src/lib.rs"),
            Some("core-shell")
        );
        assert_eq!(
            workspace.package_of("crates/core/nested/src/lib.rs"),
            Some("nested")
        );
        assert_eq!(workspace.package_of("crates/core-old/src/lib.rs"), None);
        assert_eq!(workspace.package_of("docs/roadmap.md"), None);
        assert_eq!(workspace.package_of("crates"), None);
    }
}
