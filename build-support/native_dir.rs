//! Where a native library is built once for every build of this repository.
//! Included with `#[path]` by the build scripts of `verbatim-gui` and
//! `verbatim-synth-espeak`, after `artifact_dir`.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The folder `variable` names, or else `name` in the main tree's `target`,
/// which every worktree shares. Source outside a Git repository has no
/// other tree, so it uses its own target directory.
pub fn native_dir(variable: &str, name: &str) -> PathBuf {
    println!("cargo:rerun-if-env-changed={variable}");
    if let Some(root) = std::env::var_os(variable) {
        return PathBuf::from(root);
    }
    let target = main_tree().map_or_else(
        || {
            super::artifact_dir::artifact_dir()
                .parent()
                .expect("the executables' folder is in the target directory")
                .to_path_buf()
        },
        |main| main.join("target"),
    );
    target.join(name)
}

/// The main tree's folder, which holds the `.git` folder its worktrees share.
fn main_tree() -> Option<PathBuf> {
    let output = Command::new("git")
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .output()
        .ok()?;
    let common = String::from_utf8(output.stdout).ok()?;
    let main = Path::new(common.trim_end()).parent()?;
    output.status.success().then(|| main.to_path_buf())
}
