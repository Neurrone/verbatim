//! The trees `cargo xtask ci` passed on, and those `cargo xtask check`
//! passed on for a change of documents alone (`xtask/src/check.rs`), kept
//! in a file under git's common directory, so every worktree of the
//! repository shares it. The project's push guard
//! (`.claude/hooks/guard_git.py`) refuses a `git push` whose commit's tree
//! is not listed, since a builder once pushed a red commit when a shell
//! line reported its own `echo`'s exit code in place of ci's.
//!
//! The tree recorded is that of the working tree the run checked,
//! untracked files included, taken before the run and again after it: a
//! run during which the files changed records nothing.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The file's name under git's common directory; the push guard reads the
/// same name.
pub(crate) const FILE: &str = "verbatim-ci-passed";

/// How many trees the file keeps, the latest last.
const KEPT: usize = 200;

/// Runs git in `root` with `args`, and `index` as its index if given.
fn git(root: &Path, args: &[&str], index: Option<&Path>) -> Result<String, String> {
    let mut command = Command::new("git");
    command
        .args(args)
        .current_dir(root)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE");
    if let Some(index) = index {
        command.env("GIT_INDEX_FILE", index);
    }
    let output = command
        .output()
        .map_err(|error| format!("could not run git: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "git {} failed ({}): {}",
            args.join(" "),
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// A path git printed for `root`, made absolute.
fn git_path(root: &Path, args: &[&str]) -> Result<PathBuf, String> {
    let path = PathBuf::from(git(root, args, None)?);
    Ok(if path.is_absolute() {
        path
    } else {
        root.join(path)
    })
}

/// The tree of `root`'s working tree as it is now, untracked files included
/// and ignored ones left out: the tree a commit of every change would have.
/// Built in a copy of the index, so the real one is untouched.
pub(crate) fn working_tree(root: &Path) -> Result<String, String> {
    let index = git_path(root, &["rev-parse", "--git-path", "index"])?;
    let copy = git_path(root, &["rev-parse", "--git-path", "verbatim-ci-index"])?;
    std::fs::copy(&index, &copy).map_err(|error| format!("{}: {error}", copy.display()))?;
    let tree = git(root, &["add", "-A"], Some(&copy))
        .and_then(|_| git(root, &["write-tree"], Some(&copy)));
    // The copy is only scratch; a failed removal leaves a file git ignores.
    let _ = std::fs::remove_file(&copy);
    tree
}

/// `listed` with `tree` added last, once, keeping the latest [`KEPT`].
fn with_tree(listed: &str, tree: &str) -> String {
    let mut trees: Vec<&str> = listed
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && *line != tree)
        .collect();
    trees.push(tree);
    let start = trees.len().saturating_sub(KEPT);
    let mut text = trees[start..].join("\n");
    text.push('\n');
    text
}

/// Records `tree` as passed, in the file under `root`'s git common
/// directory.
pub(crate) fn record(root: &Path, tree: &str) -> Result<PathBuf, String> {
    let file = git_path(root, &["rev-parse", "--git-common-dir"])?.join(FILE);
    // No file yet is the first pass; any other failure is reported, so a
    // file that cannot be read is never overwritten as if empty.
    let listed = match std::fs::read_to_string(&file) {
        Ok(listed) => listed,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(format!("{}: {error}", file.display())),
    };
    std::fs::write(&file, with_tree(&listed, tree))
        .map_err(|error| format!("{}: {error}", file.display()))?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tree_is_added_last_and_once() {
        assert_eq!(with_tree("", "a"), "a\n");
        assert_eq!(with_tree("a\nb\n", "a"), "b\na\n");
        assert_eq!(with_tree("a\n\nb", "c"), "a\nb\nc\n");
    }

    #[test]
    fn only_the_latest_trees_are_kept() {
        let listed: String = (0..KEPT).map(|n| n.to_string() + "\n").collect();
        let kept = with_tree(&listed, "new");
        assert_eq!(kept.lines().count(), KEPT);
        assert_eq!(kept.lines().next(), Some("1"));
        assert_eq!(kept.lines().last(), Some("new"));
    }
}
