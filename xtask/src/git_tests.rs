//! A git repository of a test's own, for the commands that read one.

use std::path::Path;

use crate::check::git;

/// The repository in a folder, or one of its worktrees.
pub(crate) struct GitRepository<'a>(pub(crate) &'a Path);

impl<'a> GitRepository<'a> {
    /// Makes one in `folder`, on the branch `branch`, that commits as no one
    /// and signs nothing.
    pub(crate) fn new(folder: &'a Path, branch: &str) -> Self {
        let repository = Self(folder);
        repository.git(&["init", "--quiet", "--initial-branch", branch]);
        for (key, value) in [
            ("user.email", "test@example.invalid"),
            ("user.name", "test"),
            ("commit.gpgsign", "false"),
        ] {
            repository.git(&["config", key, value]);
        }
        repository
    }

    /// What git says to `git_args`, failing the test if git fails.
    pub(crate) fn git(&self, git_args: &[&str]) -> String {
        git(self.0, git_args).unwrap_or_else(|error| panic!("{error}"))
    }

    /// Commits every change of the folder, or none.
    pub(crate) fn commit(&self, message: &str) {
        self.git(&["add", "--all"]);
        self.git(&["commit", "--quiet", "--allow-empty", "-m", message]);
    }
}
