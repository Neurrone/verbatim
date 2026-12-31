//! What the programs behind `cargo xtask` share: xtask itself, the
//! commands that need the end-to-end suite (`verbatim-e2e-commands`) and the
//! real-API matrix's scan (`verbatim-matrix-scan`), which xtask starts through
//! cargo so that it builds neither the suite nor the readers. What only one of
//! them uses is that one's own.
//!
//! Tier: tool, on every host.

#![cfg_attr(test, allow(clippy::wildcard_enum_match_arm))]
// Its commands poll external processes and pace measurements.
// A developer's tool, never shipped or run by Verbatim, held to the
// test code's rules.
#![allow(
    unsafe_code,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::disallowed_methods,
    clippy::exit,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::map_err_ignore,
    clippy::panic,
    clippy::panic_in_result_fn,
    clippy::string_slice,
    clippy::unreachable,
    clippy::unwrap_in_result,
    clippy::unwrap_used
)]

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

#[cfg(windows)]
pub mod contain;
pub mod plan;
pub mod replay;

/// The folder of the crates on a reducer's path, within `crates`, whose one
/// `clippy.toml` holds the determinism rule.
pub const DETERMINISTIC: &str = "crates/deterministic";

/// The folders that hold the workspace's crates; the first holds the others.
pub const CRATE_FOLDERS: [&str; 2] = ["crates", DETERMINISTIC];

/// The workspace root, the folder above xtask's.
///
/// # Panics
///
/// Never: xtask's folder has one above it.
#[must_use]
pub fn workspace_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives in the workspace root")
}

/// The directory cargo builds into: `target_env`, the `CARGO_TARGET_DIR`
/// value, when set, resolved against the workspace root as cargo resolves
/// a relative one from the root it runs in, else `target` under the root.
#[must_use]
pub fn target_dir(root: &Path, target_env: Option<&OsStr>) -> PathBuf {
    target_env.map_or_else(|| root.join("target"), |dir| root.join(dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_is_cargo_target_dir_when_set() {
        let root = Path::new("repo");
        assert_eq!(target_dir(root, None), root.join("target"));
        let elsewhere = std::env::temp_dir();
        assert_eq!(target_dir(root, Some(elsewhere.as_os_str())), elsewhere);
        assert_eq!(target_dir(root, Some(OsStr::new("out"))), root.join("out"));
    }
}
