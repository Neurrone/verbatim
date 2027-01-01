//! The dependency graph that the tier check's rules read.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde_json::Value;

/// The dependency graph the rules read: each package by its id, with its
/// name and whether it is a workspace member, its normal and build edges,
/// and, apart, its development edges.
#[derive(Debug, Default)]
pub struct Graph {
    /// Each package's name and whether it is a workspace member, by id.
    pub packages: BTreeMap<String, (String, bool)>,
    /// Each package's normal and build dependencies, by id.
    pub edges: BTreeMap<String, Vec<String>>,
    /// Those of `edges` that are build dependencies alone, each from the first
    /// to the second.
    pub build_only: BTreeSet<(String, String)>,
    /// Each package's development dependencies, by id.
    pub dev_edges: BTreeMap<String, Vec<String>>,
}

impl Graph {
    /// The graph in `cargo metadata`'s JSON.
    ///
    /// # Errors
    ///
    /// When the JSON is not `cargo metadata`'s.
    pub fn from_metadata(metadata: &Value) -> Result<Self, String> {
        let members: BTreeSet<&str> = metadata["workspace_members"]
            .as_array()
            .ok_or("cargo metadata has no workspace members")?
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let mut graph = Self::default();
        for package in metadata["packages"]
            .as_array()
            .ok_or("cargo metadata has no packages")?
        {
            let id = package["id"].as_str().ok_or("a package has no id")?;
            let name = package["name"].as_str().ok_or("a package has no name")?;
            graph
                .packages
                .insert(id.to_owned(), (name.to_owned(), members.contains(id)));
        }
        for node in metadata["resolve"]["nodes"]
            .as_array()
            .ok_or("cargo metadata has no resolved graph")?
        {
            let id = node["id"].as_str().ok_or("a node has no id")?;
            let mut deps = Vec::new();
            let mut dev_deps = Vec::new();
            for dep in node["deps"].as_array().map_or(&[][..], Vec::as_slice) {
                let kinds = dep["dep_kinds"].as_array().map_or(&[][..], Vec::as_slice);
                let Some(pkg) = dep["pkg"].as_str() else {
                    continue;
                };
                // An edge counts when any of its kinds is normal (null) or
                // build, whatever its target.
                let normal = kinds.iter().any(|kind| kind["kind"].is_null());
                if normal || kinds.iter().any(|kind| kind["kind"] == "build") {
                    deps.push(pkg.to_owned());
                    if !normal {
                        graph.build_only.insert((id.to_owned(), pkg.to_owned()));
                    }
                }
                if kinds.iter().any(|kind| kind["kind"] == "dev") {
                    dev_deps.push(pkg.to_owned());
                }
            }
            graph.edges.insert(id.to_owned(), deps);
            graph.dev_edges.insert(id.to_owned(), dev_deps);
        }
        Ok(graph)
    }

    pub(super) fn name<'a>(&'a self, id: &'a str) -> &'a str {
        self.packages.get(id).map_or(id, |(name, _)| name.as_str())
    }

    pub(super) fn is_member(&self, id: &str) -> bool {
        self.packages.get(id).is_some_and(|(_, member)| *member)
    }

    /// Every package `from` reaches, each with the path to it from `from`,
    /// shortest first.
    pub fn reached(&self, from: &str) -> BTreeMap<String, Vec<String>> {
        self.reached_by(from, |_| true)
    }

    /// The same by normal dependencies alone: what `from` is built from.
    pub(super) fn built_from(&self, from: &str) -> BTreeMap<String, Vec<String>> {
        self.reached_by(from, |edge| !self.build_only.contains(edge))
    }

    fn reached_by(
        &self,
        from: &str,
        counts: impl Fn(&(String, String)) -> bool,
    ) -> BTreeMap<String, Vec<String>> {
        let mut paths: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut queue = VecDeque::from([vec![from.to_owned()]]);
        while let Some(path) = queue.pop_front() {
            let at = path.last().expect("a path is never empty").clone();
            for next in self.edges.get(&at).map_or(&[][..], Vec::as_slice) {
                if next == from || paths.contains_key(next) || !counts(&(at.clone(), next.clone()))
                {
                    continue;
                }
                let mut longer = path.clone();
                longer.push(next.clone());
                paths.insert(next.clone(), longer.clone());
                queue.push_back(longer);
            }
        }
        paths
    }

    pub(super) fn path_names(&self, path: &[String]) -> String {
        path.iter()
            .map(|id| self.name(id))
            .collect::<Vec<_>>()
            .join(" -> ")
    }
}
