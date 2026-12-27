//! Records the commit a build is made from, for a build script whose crate
//! names it at run time. Included with `#[path]` by the build scripts of
//! `verbatim-core-shell`, `verbatim-guardian`, `verbatim-reader-windows` and
//! `verbatim-scenario-replay`, which share no build dependency.

use std::path::Path;
use std::process::Command;

/// Sets `VERBATIM_COMMIT` to the commit this build is made from (`git
/// rev-parse HEAD`) and `VERBATIM_UNCOMMITTED_CHANGES` to whether its
/// working tree has uncommitted changes (`git status --porcelain` prints
/// anything), or to `unknown` and `false` when git cannot answer, as in a
/// source archive. Reruns when HEAD, its reflog, the ref it points to or
/// the packed refs change, so a commit or a checkout does not leave a
/// stale hash: git appends to HEAD's reflog whenever HEAD's commit moves,
/// even when the branch's ref is kept only in the packed refs and has no
/// file of its own. With no reflog and no such file, the missing file is
/// watched, which reruns this script on every build. No folder is watched,
/// since cargo would rerun this script on a commit by any other worktree.
/// The index is not watched either, because git rewrites it on nearly
/// every command, which rebuilt this script's crates and everything after
/// them each time; so the uncommitted-changes flag is as it was when HEAD
/// last moved.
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
    // A path that does not exist reruns this script on every build, so one
    // is watched only where nothing else would see HEAD move.
    let mut watched: Vec<_> = ["HEAD", "logs/HEAD", "packed-refs"]
        .into_iter()
        .filter_map(path_of)
        .filter(|path| path.exists())
        .collect();
    let reflog = path_of("logs/HEAD").is_some_and(|path| path.exists());
    if let Some(branch) = git(&["symbolic-ref", "-q", "HEAD"]).and_then(|name| path_of(&name))
        && (branch.exists() || !reflog)
    {
        watched.push(branch);
    }
    for path in watched {
        println!("cargo:rerun-if-changed={}", path.display());
    }
}
