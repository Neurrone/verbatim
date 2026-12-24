//! Whether a manifest or the lock file changed in no way that reaches past
//! the packages it belongs to.

use std::collections::{BTreeMap, BTreeSet};

use toml::{Table, Value};

/// The tables of a manifest that hold dependencies, at its top level and
/// under each `target`.
const DEPENDENCIES: [&str; 3] = ["dependencies", "dev-dependencies", "build-dependencies"];

/// A dependency's table and name in a manifest, with what it says.
type Edges = BTreeMap<(String, String), Value>;

/// Whether `file`, the root's manifest, the lock file or a member's
/// manifest, differs between the texts `before` and `after` at most in its
/// comments and layout, in dependencies on the workspace's `members` that
/// only one of them has, and, in the lock file, in the lines those bring.
/// Anything it cannot tell is a change that is not settled.
///
/// A member's dependency counts only as `workspace = true` with at most
/// `features`: every such feature but `faults` is on in every test build
/// already (`crates/verbatim-test-features`), so it changes no other
/// package's build.
pub fn settled(file: &str, before: &str, after: &str, members: &BTreeSet<&str>) -> bool {
    let (Ok(before), Ok(after)) = (before.parse::<Table>(), after.parse::<Table>()) else {
        return false;
    };
    if before == after {
        return true;
    }
    match file {
        "Cargo.toml" => false,
        "Cargo.lock" => lock_settled(before, after, members),
        _ => manifest_settled(before, after, members),
    }
}

/// [`settled`] for a member's manifest whose tables differ.
fn manifest_settled(mut before: Table, mut after: Table, members: &BTreeSet<&str>) -> bool {
    let (old, new) = (take_edges(&mut before), take_edges(&mut after));
    before == after
        && old
            .keys()
            .chain(new.keys())
            .all(|key| match (old.get(key), new.get(key)) {
                (Some(old), Some(new)) => old == new,
                (Some(edge), None) | (None, Some(edge)) => {
                    members.contains(key.1.as_str()) && is_plain(edge)
                }
                (None, None) => false,
            })
}

/// Whether `edge`, a dependency on a member, is only the workspace's, with
/// at most features of its own, `faults` not among them.
fn is_plain(edge: &Value) -> bool {
    edge.as_table().is_some_and(|edge| {
        edge.get("workspace") == Some(&Value::Boolean(true))
            && edge.iter().all(|(key, value)| match key.as_str() {
                "workspace" => true,
                "features" => value
                    .as_array()
                    .is_some_and(|on| on.iter().all(|f| f.as_str().is_some_and(|f| f != "faults"))),
                _ => false,
            })
    })
}

/// Takes every dependency out of `manifest`, leaving no empty table.
fn take_edges(manifest: &mut Table) -> Edges {
    let mut edges = Edges::new();
    take_from(manifest, "", &mut edges);
    if let Some(Value::Table(targets)) = manifest.get_mut("target") {
        for (target, tables) in targets.iter_mut() {
            if let Value::Table(tables) = tables {
                take_from(tables, target, &mut edges);
            }
        }
        targets.retain(|_, tables| tables.as_table().is_none_or(|tables| !tables.is_empty()));
        if targets.is_empty() {
            manifest.remove("target");
        }
    }
    edges
}

/// Takes the dependencies out of `tables`, those of `target` or, for the
/// empty name, of every one, into `edges`.
fn take_from(tables: &mut Table, target: &str, edges: &mut Edges) {
    for kind in DEPENDENCIES {
        if tables.get(kind).is_some_and(Value::is_table)
            && let Some(Value::Table(dependencies)) = tables.remove(kind)
        {
            edges.extend(
                dependencies
                    .into_iter()
                    .map(|(name, edge)| ((format!("{target} {kind}"), name), edge)),
            );
        }
    }
}

/// [`settled`] for a lock file whose tables differ: only the dependencies
/// of its packages without a source, which are the workspace's, may, and
/// only by names of `members`.
fn lock_settled(mut before: Table, mut after: Table, members: &BTreeSet<&str>) -> bool {
    let (old, new) = (take_locked(&mut before), take_locked(&mut after));
    before == after
        && old.keys().eq(new.keys())
        && old.iter().zip(new.iter()).all(|((_, old), (_, new))| {
            old.symmetric_difference(new)
                .all(|name| members.contains(name.as_str()))
        })
}

/// Takes the dependencies of `lock`'s packages without a source out of it,
/// by the package's name.
fn take_locked(lock: &mut Table) -> BTreeMap<String, BTreeSet<String>> {
    let mut taken = BTreeMap::new();
    let packages = lock.get_mut("package").and_then(Value::as_array_mut);
    for package in packages
        .into_iter()
        .flatten()
        .filter_map(Value::as_table_mut)
    {
        if package.contains_key("source") {
            continue;
        }
        let Some(name) = package.get("name").and_then(Value::as_str) else {
            continue;
        };
        let name = name.to_owned();
        let dependencies = package.remove("dependencies");
        let names = dependencies
            .iter()
            .filter_map(Value::as_array)
            .flatten()
            .filter_map(|name| name.as_str().map(str::to_owned))
            .collect();
        taken.insert(name, names);
    }
    taken
}

#[cfg(test)]
mod tests {
    use super::*;

    const MEMBER: &str = "crates/a/Cargo.toml";

    fn is_settled(file: &str, before: &str, after: &str) -> bool {
        let members = BTreeSet::from(["a", "b", "c"]);
        let settled = settled(file, before, after, &members);
        // Adding and taking away are judged alike.
        assert_eq!(settled, super::settled(file, after, before, &members));
        settled
    }

    /// Comments and a dependency on another member, for any target and of
    /// any kind, are settled; a third-party one, one that changed, a feature
    /// or any other key of the manifest is not, nor is a text that does not
    /// parse.
    #[test]
    fn a_manifest_is_settled_when_only_comments_and_members_edges_change() {
        let base = "[package]\nname = \"a\"\n[dependencies]\nb.workspace = true\n";
        for after in [
            "# Why.\n[package]\nname = \"a\"\n\n[dependencies]\n# And this.\nb.workspace = true\n",
            "[package]\nname = \"a\"\n",
            "[package]\nname = \"a\"\n[dependencies]\nb.workspace = true\nc = { workspace = true, features = [\"sim\"] }\n",
            "[package]\nname = \"a\"\n[dependencies]\nb.workspace = true\n[dev-dependencies]\nc.workspace = true\n",
            "[package]\nname = \"a\"\n[dependencies]\nb.workspace = true\n[target.'cfg(windows)'.dependencies]\nc.workspace = true\n",
        ] {
            assert!(is_settled(MEMBER, base, after), "{after}");
        }
        for after in [
            "[package]\nname = \"a\"\n[dependencies]\nb.workspace = true\nserde.workspace = true\n",
            "[package]\nname = \"a\"\n[dependencies]\nb = { workspace = true, features = [\"sim\"] }\n",
            "[package]\nname = \"a\"\n[dependencies]\nb.workspace = true\nc = { workspace = true, features = [\"faults\"] }\n",
            "[package]\nname = \"a\"\n[dependencies]\nb.workspace = true\nc = { workspace = true, optional = true }\n",
            "[package]\nname = \"a\"\n[dependencies]\nb.workspace = true\nc = { package = \"serde\", version = \"1\" }\n",
            "[package]\nname = \"a\"\n[dependencies]\nb.workspace = true\n[features]\nsim = []\n",
            "[package]\nname = \"a\"\n[dependencies]\nb.workspace = true\n[lib]\ntest = false\n",
            "[package\n",
        ] {
            assert!(!is_settled(MEMBER, base, after), "{after}");
        }
    }

    /// The root's manifest is settled only when nothing but its comments
    /// changes: a line of its dependencies may be anything's version.
    #[test]
    fn the_roots_manifest_is_settled_only_by_its_comments() {
        let base = "[workspace.dependencies]\nb = { path = \"crates/b\" }\n";
        assert!(is_settled("Cargo.toml", base, &format!("# Why.\n{base}")));
        assert!(!is_settled(
            "Cargo.toml",
            base,
            &format!("{base}c = {{ path = \"crates/c\" }}\n")
        ));
    }

    /// The lock file is settled when only members' names come and go in
    /// members' dependencies; a third-party name, a version and a package
    /// that comes or goes are not.
    #[test]
    fn the_lock_file_is_settled_when_only_members_edges_change() {
        let lock = |of_a: &str, of_serde: &str, version: &str, more: &str| {
            format!(
                "version = 4\n[[package]]\nname = \"a\"\nversion = \"0.1.0\"\ndependencies = [{of_a}]\n[[package]]\nname = \"serde\"\nversion = \"{version}\"\nsource = \"registry\"\ndependencies = [{of_serde}]\n{more}"
            )
        };
        let base = lock("\"b\"", "\"derive\"", "1", "");
        assert!(is_settled(
            "Cargo.lock",
            &base,
            &lock("\"b\", \"c\"", "\"derive\"", "1", "")
        ));
        for after in [
            lock("\"b\", \"serde\"", "\"derive\"", "1", ""),
            lock("\"b\"", "\"derive\", \"b\"", "1", ""),
            lock("\"b\"", "\"derive\"", "2", ""),
            lock(
                "\"b\"",
                "\"derive\"",
                "1",
                "[[package]]\nname = \"c\"\nversion = \"0.1.0\"\n",
            ),
        ] {
            assert!(!is_settled("Cargo.lock", &base, &after), "{after}");
        }
    }
}
