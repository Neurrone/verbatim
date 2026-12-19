//! Which NVDA build the `nvda` submodule pins, and whether an installed
//! NVDA is that build: NVDA's reference runs (`crate::nvda_run`) and
//! `cargo xtask nvda capture` are made only with the pinned build.

use std::path::Path;

/// The `nvda` submodule's pin under `root`, which a worktree without the
/// submodule has too, as `git describe --tags --always` words it, and whether it is the build `nvda_version` names: an
/// NVDA alpha's version ends with its commit after a comma
/// (`alpha-58022,732d1ce2`), and a release's is the submodule's tag
/// without its `release-` prefix.
#[must_use]
pub fn submodule_pin(root: &Path, nvda_version: &str) -> (String, Option<bool>) {
    let git = |folder: &Path, args: &[&str]| -> Option<String> {
        use std::os::windows::process::CommandExt as _;
        let output = std::process::Command::new("git")
            .creation_flags(crate::CREATE_NO_WINDOW)
            .arg("-C")
            .arg(folder)
            .args(args)
            .output()
            .ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
    };
    let Some(commit) = git(root, &["rev-parse", "HEAD:nvda"]) else {
        return (
            "(the nvda submodule's commit could not be read)".to_owned(),
            None,
        );
    };
    let nvda = root.join("nvda");
    let short: String = commit.chars().take(9).collect();
    let described =
        git(&nvda, &["describe", "--tags", "--always", &commit]).unwrap_or_else(|| short.clone());
    let tags = git(&nvda, &["tag", "--points-at", &commit]).unwrap_or_default();
    let tags: Vec<&str> = tags.lines().collect();
    (
        format!("{short} ({described})"),
        pin_matches(&commit, &tags, nvda_version),
    )
}

/// Whether the submodule at `commit`, tagged `tags`, is the build
/// `nvda_version` names; `None` when the version names neither a commit
/// of at least seven hex digits nor a release.
fn pin_matches(commit: &str, tags: &[&str], nvda_version: &str) -> Option<bool> {
    if let Some((_, built)) = nvda_version.rsplit_once(',') {
        let built = built.trim();
        if built.len() >= 7 && built.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some(commit.starts_with(&built.to_ascii_lowercase()));
        }
        return None;
    }
    let release = nvda_version
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_digit());
    release.then(|| tags.contains(&format!("release-{nvda_version}").as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pin_is_matched_by_the_commit_or_the_release_nvda_s_version_names() {
        let commit = "732d1ce2f0123456789abcdef0123456789abcde";
        assert_eq!(pin_matches(commit, &[], "alpha-58022,732d1ce2"), Some(true));
        assert_eq!(
            pin_matches(commit, &[], "alpha-58022,0123abcd"),
            Some(false)
        );
        assert_eq!(
            pin_matches(commit, &["release-2026.3"], "2026.3"),
            Some(true)
        );
        assert_eq!(pin_matches(commit, &[], "2026.3"), Some(false));
        assert_eq!(pin_matches(commit, &[], "source-master"), None);
    }

    /// A commit of fewer than seven hex digits names no build: one digit
    /// would match a sixteenth of all commits.
    #[test]
    fn a_built_commit_shorter_than_seven_digits_names_no_build() {
        let commit = "732d1ce2f0123456789abcdef0123456789abcde";
        assert_eq!(pin_matches(commit, &[], "alpha-1,7"), None);
        assert_eq!(pin_matches(commit, &[], "alpha-1,732d1c"), None);
        assert_eq!(pin_matches(commit, &[], "alpha-1,732d1ce"), Some(true));
    }
}
