//! The check that `verbatim-test-features` turns on every feature the
//! workspace's members declare, but `faults`.
//!
//! `cargo xtask check` passes that crate beside each `-p`, so that what it
//! builds is what a build of the whole workspace builds; a feature missing
//! there builds the packages below it twice, which nothing else shows.

use serde_json::Value;

/// The crate that turns the features on.
pub const PACKAGE: &str = "verbatim-test-features";

/// The features no ordinary build turns on: `default`, which cargo does, and
/// `faults`, whose steps turn it on for themselves.
const LEFT_OUT: [&str; 2] = ["default", "faults"];

/// Checks `metadata`, `cargo metadata`'s JSON.
///
/// # Errors
///
/// Each member's feature that [`PACKAGE`]'s manifest does not name, or that
/// the JSON is not `cargo metadata`'s.
pub fn check(metadata: &Value) -> Result<(), String> {
    let members = metadata["workspace_members"]
        .as_array()
        .ok_or("cargo metadata has no workspace members")?;
    let packages: Vec<&Value> = metadata["packages"]
        .as_array()
        .ok_or("cargo metadata has no packages")?
        .iter()
        .filter(|package| members.contains(&package["id"]))
        .collect();
    let on = packages
        .iter()
        .find(|package| package["name"] == PACKAGE)
        .and_then(|package| package["dependencies"].as_array())
        .ok_or_else(|| format!("cargo metadata has no {PACKAGE} with dependencies"))?;
    let mut missing = Vec::new();
    for package in packages {
        let features = package["features"]
            .as_object()
            .ok_or("a package has no features")?;
        for feature in features.keys() {
            let named = on.iter().any(|dependency| {
                dependency["name"] == package["name"]
                    && dependency["features"]
                        .as_array()
                        .is_some_and(|on| on.iter().any(|on| on == feature))
            });
            if !named && !LEFT_OUT.contains(&feature.as_str()) {
                missing.push(format!(
                    "crates/{PACKAGE}/Cargo.toml does not turn on {}'s feature {feature}",
                    package["name"]
                        .as_str()
                        .unwrap_or("a package without a name"),
                ));
            }
        }
    }
    if missing.is_empty() {
        Ok(())
    } else {
        Err(missing.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A member's feature the crate does not name fails the check; `faults`,
    /// `default` and a third-party package's do not.
    #[test]
    fn a_members_feature_the_crate_does_not_name_fails() {
        let metadata = |on: &[&str]| {
            serde_json::json!({
                "workspace_members": ["a", "t"],
                "packages": [
                    {"id": "a", "name": "a", "dependencies": [],
                     "features": {"default": [], "faults": [], "sim": [], "rig": []}},
                    {"id": "s", "name": "serde", "dependencies": [], "features": {"derive": []}},
                    {"id": "t", "name": PACKAGE, "features": {},
                     "dependencies": [{"name": "a", "features": on}]},
                ],
            })
        };
        assert_eq!(check(&metadata(&["sim", "rig"])), Ok(()));
        assert_eq!(
            check(&metadata(&["rig"])),
            Err(
                "crates/verbatim-test-features/Cargo.toml does not turn on a's feature sim"
                    .to_owned()
            )
        );
    }
}
