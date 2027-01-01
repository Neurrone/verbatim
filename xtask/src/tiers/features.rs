//! Which features the product may turn on, and which only tests and the replay do.

use serde_json::Value;

use super::{Tier, tier_of};

/// The features only tests and the replay turn on.
const TEST_FEATURES: &[&str] = &["fixtures", "replay", "rig", "sim", "test-support"];

/// The features the product may turn on.
const PRODUCT_FEATURES: &[&str] = &["default", "serde"];

/// Each product crate of `metadata` that turns a test feature on for the
/// product, by a dependency or by a feature of its own that is no test's, its
/// own test feature or another crate's
/// (ADR 0007, "The rewrite", "Verification"), and each that declares a feature
/// neither list has, which would otherwise be turned on unchecked.
pub(super) fn test_feature_offences(metadata: &Value, tiers: &[(Tier, &[&str])]) -> Vec<String> {
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
    let test = |value: &Value| {
        value
            .as_str()
            .is_some_and(|name| TEST_FEATURES.contains(&name))
    };
    let mut found = Vec::new();
    for package in list(&metadata["packages"]) {
        let name = package["name"].as_str().unwrap_or_default();
        if tier_of(tiers, name).is_none_or(|tier| tier == Tier::Tool) {
            continue;
        }
        let declared = package["features"].as_object();
        for (feature, turned_on) in declared.into_iter().flatten() {
            let feature = feature.as_str();
            if TEST_FEATURES.contains(&feature) {
                continue;
            }
            for entry in list(turned_on).iter().filter_map(Value::as_str) {
                // Another crate's is named after it: `crate/feature`, or
                // `crate?/feature` for an optional one.
                let named = entry.rsplit_once('/').map_or(entry, |(_, named)| named);
                if TEST_FEATURES.contains(&named) {
                    found.push(format!(
                        "{name} turns the test feature {entry} on by its feature {feature}"
                    ));
                }
            }
            if !PRODUCT_FEATURES.contains(&feature) {
                found.push(format!(
                    "{name}'s feature {feature} is in neither TEST_FEATURES nor PRODUCT_FEATURES: add it in xtask/src/tiers/features.rs"
                ));
            }
        }
        for dependency in list(&package["dependencies"]) {
            if dependency["kind"] != "dev" && list(&dependency["features"]).iter().any(test) {
                found.push(format!(
                    "{name} turns a test feature of {} on for the product",
                    dependency["name"].as_str().unwrap_or_default()
                ));
            }
        }
    }
    found
}
