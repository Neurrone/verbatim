//! The UIA facts workflow's trigger (`.github/workflows/uia-facts.yml`)
//! names every main-workspace crate the `uia-facts` workspace builds, so a
//! change to any of them runs the facts again. The crates are the ones
//! `uia-facts/Cargo.toml` takes by path and everything those depend on by
//! a normal or build edge that is not optional, read from the main
//! workspace's `cargo metadata`, which holds the same crates, so no second
//! `cargo metadata` runs. The main workspace's metadata turns on every
//! feature, so an optional dependency counts as not built: `uia-facts`
//! turns on no feature, and no crate it builds has a default one.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::Value;

use crate::tiers::Graph;

/// The workflow whose trigger lists the crates.
const WORKFLOW: &str = ".github/workflows/uia-facts.yml";

/// Checks the trigger's `crates/<folder>/**` paths against the crates the
/// facts build.
///
/// # Errors
///
/// When a crate the facts build is not listed, a listed crate is not
/// built, or a manifest or the metadata cannot be read.
pub fn check(root: &Path, metadata: &Value) -> Result<(), String> {
    let built = built_crates(root, metadata)?;
    let workflow = std::fs::read_to_string(root.join(WORKFLOW))
        .map_err(|error| format!("{WORKFLOW}: {error}"))?;
    let problems = mismatches(&built, &listed_crates(&workflow));
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

/// The folders, from the root, of the main-workspace crates `uia-facts`
/// builds.
fn built_crates(root: &Path, metadata: &Value) -> Result<BTreeSet<String>, String> {
    let manifest = std::fs::read_to_string(root.join("uia-facts/Cargo.toml"))
        .map_err(|error| format!("uia-facts/Cargo.toml: {error}"))?;
    let manifest: toml::Table = manifest
        .parse()
        .map_err(|error| format!("uia-facts/Cargo.toml: {error}"))?;
    let seeds: BTreeSet<String> = manifest
        .get("workspace")
        .and_then(|workspace| workspace.get("dependencies"))
        .and_then(toml::Value::as_table)
        .ok_or("uia-facts/Cargo.toml has no [workspace.dependencies]")?
        .values()
        .filter_map(|dependency| dependency.get("path")?.as_str()?.strip_prefix("../"))
        .map(str::to_owned)
        .collect();
    let graph = Graph::from_metadata(metadata)?;
    let workspace_root = slashes(
        metadata["workspace_root"]
            .as_str()
            .ok_or("cargo metadata has no workspace root")?,
    );
    let mut folder_of = BTreeMap::new();
    // Each package's optional dependencies, by name: `uia-facts` turns on
    // no feature, and no crate it builds has a default feature.
    let mut optional: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for package in metadata["packages"]
        .as_array()
        .ok_or("cargo metadata has no packages")?
    {
        let (Some(id), Some(manifest)) =
            (package["id"].as_str(), package["manifest_path"].as_str())
        else {
            continue;
        };
        optional.insert(
            id.to_owned(),
            package["dependencies"]
                .as_array()
                .ok_or_else(|| format!("cargo metadata gives {id} no dependencies"))?
                .iter()
                .filter(|dependency| dependency["optional"] == true)
                .filter_map(|dependency| dependency["name"].as_str().map(str::to_owned))
                .collect(),
        );
        if let Some(folder) = slashes(manifest)
            .strip_suffix("/Cargo.toml")
            .and_then(|dir| dir.strip_prefix(&workspace_root))
        {
            folder_of.insert(id.to_owned(), folder.trim_start_matches('/').to_owned());
        }
    }
    let mut pending: Vec<&String> = folder_of
        .iter()
        .filter(|(_, folder)| seeds.contains(*folder))
        .map(|(id, _)| id)
        .collect();
    if pending.len() != seeds.len() {
        return Err(format!(
            "uia-facts/Cargo.toml takes {seeds:?} by path, not all of them crates of the main workspace"
        ));
    }
    let mut reached: BTreeSet<&String> = pending.iter().copied().collect();
    while let Some(id) = pending.pop() {
        let optional = &optional[id];
        for dependency in graph.edges.get(id).into_iter().flatten() {
            let name = graph.packages.get(dependency).map(|(name, _)| name);
            if name.is_some_and(|name| optional.contains(name)) {
                continue;
            }
            if let Some((id, _)) = folder_of.get_key_value(dependency)
                && reached.insert(id)
            {
                pending.push(id);
            }
        }
    }
    Ok(reached
        .into_iter()
        .map(|id| folder_of[id].clone())
        .collect())
}

/// The crate folders the workflow's trigger lists, as `crates/<folder>`.
fn listed_crates(workflow: &str) -> BTreeSet<String> {
    workflow
        .lines()
        .filter_map(|line| {
            line.trim()
                .strip_prefix("- \"")?
                .strip_suffix("/**\"")
                .filter(|path| path.starts_with("crates/"))
                .map(str::to_owned)
        })
        .collect()
}

/// A line for each crate built but not listed, and each listed but not
/// built.
fn mismatches(built: &BTreeSet<String>, listed: &BTreeSet<String>) -> Vec<String> {
    let missing = built.difference(listed).map(|folder| {
        format!("{WORKFLOW}: uia-facts builds {folder}, which the trigger's paths do not list")
    });
    let extra = listed.difference(built).map(|folder| {
        format!("{WORKFLOW}: the trigger lists {folder}, which uia-facts does not build")
    });
    missing.chain(extra).collect()
}

/// `path` with `\` turned to `/`.
fn slashes(path: &str) -> String {
    path.replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_trigger_names_its_crates_and_nothing_else() {
        let workflow = "    paths:\n      - \"uia-facts/**\"\n      - \"crates/a/**\"\n      - \"Cargo.toml\"\n";
        assert_eq!(
            listed_crates(workflow),
            BTreeSet::from(["crates/a".to_owned()])
        );
    }

    #[test]
    fn a_crate_built_but_unlisted_or_listed_but_unbuilt_is_a_finding() {
        let built = BTreeSet::from(["crates/a".to_owned(), "crates/b".to_owned()]);
        let listed = BTreeSet::from(["crates/a".to_owned(), "crates/c".to_owned()]);
        let found = mismatches(&built, &listed);
        assert_eq!(found.len(), 2);
        assert!(found[0].contains("builds crates/b"));
        assert!(found[1].contains("lists crates/c"));
        assert_eq!(mismatches(&built, &built), Vec::<String>::new());
    }

    /// A crate that a built one may depend on, by a feature `uia-facts` does not
    /// turn on, is not built.
    #[test]
    fn the_crates_built_are_those_taken_and_what_they_always_depend_on() {
        let root = verbatim_test_temp::TempFolder::new("xtask-uia-facts");
        root.write(
            "uia-facts/Cargo.toml",
            "[workspace.dependencies]\na = { path = \"../crates/a\" }\nserde = \"1\"\n",
        );
        let package = |name: &str, dependencies: Value| {
            let manifest = format!("C:\\w\\crates\\{name}\\Cargo.toml");
            serde_json::json!({ "id": name, "name": name, "manifest_path": manifest, "dependencies": dependencies })
        };
        let none = || serde_json::json!([]);
        let on = |name: &str| serde_json::json!({ "pkg": name, "dep_kinds": [{ "kind": null }] });
        let of_a = serde_json::json!([
            { "name": "b", "optional": false },
            { "name": "c", "optional": true },
        ]);
        let metadata = serde_json::json!({
            "workspace_root": "C:\\w",
            "workspace_members": ["a", "b", "c", "d"],
            "packages": [package("a", of_a), package("b", none()), package("c", none()), package("d", none())],
            "resolve": { "nodes": [
                { "id": "a", "deps": [on("b"), on("c")] },
                { "id": "b", "deps": [] },
                { "id": "c", "deps": [] },
                { "id": "d", "deps": [on("a")] },
            ]},
        });
        let built = ["crates/a", "crates/b"].map(str::to_owned);
        assert_eq!(built_crates(&root, &metadata), Ok(built.into()));
    }
}
