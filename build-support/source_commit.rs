//! Records the commit a build is made from, for a build script whose crate
//! names it at run time. Included with `#[path]` by the build scripts of
//! `verbatim-app` and `verbatim-replay`, which share no build dependency.

use std::path::Path;
use std::process::Command;

/// Sets `VERBATIM_COMMIT` to the commit this build is made from (`git
/// rev-parse HEAD`) and `VERBATIM_UNCOMMITTED_CHANGES` to whether its
/// working tree has uncommitted changes (`git status --porcelain` prints
/// anything), or to `unknown` and `false` when git cannot answer, as in a
/// source archive. Reruns when HEAD, the ref it points to or the packed
/// refs change, so a commit or a checkout does not leave a stale hash; a
/// ref kept only in the packed refs has no file yet, so its folder is
/// watched instead, which the commit that writes it changes. The index is
/// not watched, because git rewrites it on nearly every command, which
/// rebuilt this script's crates and everything after them each time; so
/// the uncommitted-changes flag is as it was when HEAD last moved.
pub fn source_commit(manifest_dir: &Path) {
    let git = |args: &[&str]| -> Option<String> {
        let output = Command::new("git")
            .args(args)
            .current_dir(manifest_dir)
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        Some(String::from_utf8(output.stdout).ok()?.trim_end().to_owned())
    };
    let commit = git(&["rev-parse", "HEAD"]);
    let status = git(&["--no-optional-locks", "status", "--porcelain"]);
    let (commit, uncommitted_changes) = match (commit, status) {
        (Some(commit), Some(status)) => (commit, !status.is_empty()),
        _ => ("unknown".to_owned(), false),
    };
    println!("cargo:rustc-env=VERBATIM_COMMIT={commit}");
    println!("cargo:rustc-env=VERBATIM_UNCOMMITTED_CHANGES={uncommitted_changes}");

    let path_of =
        |name: &str| git(&["rev-parse", "--git-path", name]).map(|path| manifest_dir.join(path));
    // A path that does not exist would rerun this script on every build.
    let mut watched: Vec<_> = ["HEAD", "packed-refs"]
        .into_iter()
        .filter_map(path_of)
        .filter(|path| path.exists())
        .collect();
    if let Some(branch) = git(&["symbolic-ref", "-q", "HEAD"]).and_then(|name| path_of(&name)) {
        if branch.exists() {
            watched.push(branch);
        } else if let Some(folder) = branch.parent().filter(|folder| folder.exists()) {
            watched.push(folder.to_path_buf());
        }
    }
    for path in watched {
        println!("cargo:rerun-if-changed={}", path.display());
    }
}
