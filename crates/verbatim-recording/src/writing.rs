//! The files a process replaces while it runs: the [`Disk`] they are written to, and
//! [`replace`], the one way a file is written over, so that no failure loses it. The
//! disk whose calls are recorded is made where the writer's calls are
//! (`verbatim-core-live`'s `settings_disk`).
//!
//! Portions derive from NVDA (Copyright (C) NV Access Limited and
//! contributors, GPL 2 or later): the flushed temporary file renamed over the
//! target, from `nvda/source/fileUtils.py` 20 to 43 (`FaultTolerantFile`).

use std::io;
#[cfg(any(test, feature = "test-support"))]
use std::io::Write as _;
use std::path::{Path, PathBuf};

/// Writes `contents` to `path` through a temporary file, flushed, closed and
/// renamed over it, so that a power loss leaves the old file or the new one.
///
/// # Errors
///
/// The disk's, with the file it failed at; the one at `path` is then left whole.
pub fn replace<D: Disk>(
    disk: &mut D,
    path: &Path,
    contents: &[u8],
) -> Result<(), (PathBuf, io::Error)> {
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    let written = disk.create(&temp).and_then(|mut file| {
        disk.write(&mut file, contents)?;
        disk.flush(&mut file)
    });
    written.map_err(|error| (temp.clone(), error))?;
    disk.rename(&temp, path)
        .map_err(|error| (path.to_path_buf(), error))
}

/// The disk as whatever writes a file uses it: the machine's own, each call on it
/// recorded, or a test's.
pub trait Disk: Send + 'static {
    /// A file being written, closed when dropped.
    type File;

    /// Makes the file at `path`, empty, in place of any there.
    ///
    /// # Errors
    ///
    /// The disk's.
    fn create(&mut self, path: &Path) -> io::Result<Self::File>;

    /// Writes `contents` to `file`.
    ///
    /// # Errors
    ///
    /// The disk's.
    fn write(&mut self, file: &mut Self::File, contents: &[u8]) -> io::Result<()>;

    /// Has the disk hold what was written to `file`.
    ///
    /// # Errors
    ///
    /// The disk's.
    fn flush(&mut self, file: &mut Self::File) -> io::Result<()>;

    /// Renames `from` as `to`, in place of any file there.
    ///
    /// # Errors
    ///
    /// The disk's.
    fn rename(&mut self, from: &Path, to: &Path) -> io::Result<()>;

    /// Makes the folder at `path`, and nothing where there is one.
    ///
    /// # Errors
    ///
    /// The disk's.
    fn create_dir_all(&mut self, path: &Path) -> io::Result<()>;
}

/// The machine's own disk, for a test or a tool that writes files with no recorder.
#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Copy, Debug)]
pub struct RealDisk;

#[cfg(any(test, feature = "test-support"))]
impl Disk for RealDisk {
    type File = std::fs::File;

    fn create(&mut self, path: &Path) -> io::Result<std::fs::File> {
        std::fs::File::create(path)
    }

    fn write(&mut self, file: &mut std::fs::File, contents: &[u8]) -> io::Result<()> {
        file.write_all(contents)
    }

    fn flush(&mut self, file: &mut std::fs::File) -> io::Result<()> {
        file.sync_all()
    }

    fn rename(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        // On Windows it replaces a file already there.
        std::fs::rename(from, to)
    }

    fn create_dir_all(&mut self, path: &Path) -> io::Result<()> {
        std::fs::create_dir_all(path)
    }
}
