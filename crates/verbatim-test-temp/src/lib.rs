//! A folder of one test's own under the system temp folder
//! (`books/dev/src/reference/crates/verbatim-test-temp.md`).
//!
//! A test that fails leaves its folder for inspection, and a later run can
//! have the same process id, so a folder is never named by the process
//! alone: it is the first of `verbatim-<name>-<process>-<number>`, numbered
//! from 0, that creating it makes. Creating a folder fails when one is
//! there, so no two tests or runs ever share one, and a folder a failed run
//! left is passed over and kept.

// A test-only crate, which may panic as test code does
// (`docs/design/lints-and-unsafe.md`, section 1).
#![allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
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

use std::fs;
use std::io;
use std::ops::Deref;
use std::path::{Path, PathBuf};

/// A folder of one test's own, created empty and removed when it is dropped.
/// A failure to remove it panics, failing the test, unless the thread is
/// already panicking, when the folder is left for inspection.
#[derive(Debug)]
pub struct TempFolder(PathBuf);

impl TempFolder {
    /// Creates the test's folder under the system temp folder, named for
    /// `name`.
    ///
    /// # Panics
    ///
    /// Panics when the folder cannot be created for any reason but one being
    /// there already.
    #[must_use]
    pub fn new(name: &str) -> Self {
        Self::create(name)
            .unwrap_or_else(|error| panic!("create the test's own temp folder: {error}"))
    }

    /// [`TempFolder::new`], for code that returns its errors rather than
    /// failing a test.
    ///
    /// # Errors
    ///
    /// When the folder cannot be created for any reason but one being there
    /// already.
    pub fn create(name: &str) -> io::Result<Self> {
        Self::under(&std::env::temp_dir(), name)
    }

    /// Removes the folder with what it holds, returning a failure rather
    /// than panicking as dropping it does.
    ///
    /// # Errors
    ///
    /// When the folder or something in it cannot be removed; the folder is
    /// then left.
    pub fn remove(mut self) -> io::Result<()> {
        let path = std::mem::take(&mut self.0);
        // Dropping it would remove the folder again.
        std::mem::forget(self);
        fs::remove_dir_all(&path).map_err(|error| {
            io::Error::new(error.kind(), format!("remove {}: {error}", path.display()))
        })
    }

    /// The first of `name`'s folders under `parent` that creating makes.
    fn under(parent: &Path, name: &str) -> io::Result<Self> {
        let base = format!("verbatim-{name}-{}", std::process::id());
        for number in 0_u32.. {
            let folder = parent.join(format!("{base}-{number}"));
            match fs::create_dir(&folder) {
                Ok(()) => return Ok(Self(folder)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::other(
            "every number of the test's folders is taken",
        ))
    }

    /// The folder's path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Deref for TempFolder {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for TempFolder {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            fs::remove_dir_all(&self.0)
                .unwrap_or_else(|error| panic!("remove {}: {error}", self.0.display()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder a failed run left, whose process had this one's number, is
    /// passed over and kept.
    #[test]
    fn a_folder_a_failed_run_left_is_passed_over_and_kept() {
        let left = TempFolder::new("test-temp-left-behind");
        let next = TempFolder::new("test-temp-left-behind");
        assert_ne!(left.path(), next.path());
        assert!(left.is_dir() && next.is_dir());
    }

    #[test]
    fn a_folder_is_created_empty_and_removed_with_what_it_holds() {
        let folder = TempFolder::new("test-temp-removed");
        let path = folder.to_path_buf();
        assert_eq!(fs::read_dir(&path).expect("lists").count(), 0);
        fs::create_dir(path.join("inner")).expect("creates a folder in it");
        fs::write(path.join("inner").join("file"), b"x").expect("writes in it");
        drop(folder);
        assert!(!path.exists());
    }

    #[test]
    fn a_folder_is_kept_when_its_test_panics() {
        let (sender, receiver) = std::sync::mpsc::channel();
        let failed = std::thread::spawn(move || {
            let folder = TempFolder::new("test-temp-kept");
            sender.send(folder.to_path_buf()).expect("sends");
            panic!("the test fails");
        })
        .join();
        assert!(failed.is_err());
        let path = receiver.recv().expect("the folder's path");
        assert!(path.is_dir(), "{} is kept", path.display());
        fs::remove_dir_all(&path).expect("removes it");
    }

    #[test]
    fn a_folder_removed_by_hand_returns_its_failure() {
        let folder = TempFolder::create("test-temp-by-hand").expect("creates");
        let path = folder.to_path_buf();
        fs::write(path.join("file"), b"x").expect("writes in it");
        folder.remove().expect("removes it");
        assert!(!path.exists());
        let folder = TempFolder::create("test-temp-gone").expect("creates");
        fs::remove_dir(folder.path()).expect("removes it first");
        assert_eq!(
            folder.remove().expect_err("nothing to remove").kind(),
            io::ErrorKind::NotFound
        );
    }

    #[test]
    fn a_failure_other_than_a_folder_there_is_returned() {
        let folder = TempFolder::new("test-temp-parent");
        let missing = folder.join("missing");
        let error = TempFolder::under(&missing, "child").expect_err("no parent");
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }
}
