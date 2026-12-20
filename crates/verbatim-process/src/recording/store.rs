//! A recording's blob store on disk: the `blobs` folder beside a log's segments, each distinct content
//! one file named by its hash. A store runs on the calling thread with no
//! lock held: its bytes are written under a part file's name no other
//! writer uses, then renamed to the hash without replacing, so a hash's
//! name appears only over whole bytes, and two writers of one content
//! never tear each other's file.

use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use verbatim_recording::blob::Hash;
use verbatim_recording::recorder::Store;
use verbatim_win32::segment::rename_new;

/// The `blobs` folder a log's blobs are stored in.
#[derive(Debug)]
pub struct BlobFolder {
    folder: PathBuf,
}

impl BlobFolder {
    /// The store in `folder`, which the guardian made before it started any
    /// process that stores.
    #[must_use]
    pub const fn new(folder: PathBuf) -> Self {
        Self { folder }
    }
}

impl Store for BlobFolder {
    /// The folder is outside the log's segments, so the sink took none of
    /// the blob's bytes.
    fn put(&self, hash: Hash, part: &str, bytes: &[u8]) -> Result<u64, String> {
        let name = self.folder.join(hash.to_string());
        let failed = |path: &Path, error: io::Error| format!("{}: {error}", path.display());
        if fs::exists(&name).map_err(|error| failed(&name, error))? {
            return Ok(0);
        }
        let part = self.folder.join(part);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&part)
            .map_err(|error| failed(&part, error))?;
        file.write_all(bytes)
            .map_err(|error| failed(&part, error))?;
        drop(file);
        settle(&part, &name).map(|()| 0)
    }
}

/// Renames the part file `part`, whole, to its hash's `name`; when another
/// writer stored the same bytes under `name` first, deletes `part`
/// instead. A failed rename leaves `part` for finalizing to delete.
fn settle(part: &Path, name: &Path) -> Result<(), String> {
    let failed = |path: &Path, error: io::Error| format!("{}: {error}", path.display());
    match rename_new(part, name) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            fs::remove_file(part).map_err(|error| failed(part, error))
        }
        Err(error) => Err(failed(name, error)),
    }
}

#[cfg(test)]
mod tests {
    use verbatim_recording::load::BlobSource as _;
    use verbatim_recording::recorder::{Store as _, hash_of};
    use verbatim_test_temp::TempFolder;

    use super::BlobFolder;

    /// Two stores of one content leave one whole file under its hash and
    /// no part file; the second finds the name and writes nothing.
    #[test]
    fn one_content_is_one_file() {
        let folder = TempFolder::new("blob-folder");
        let store = BlobFolder::new(folder.path().to_owned());
        let hash = hash_of(b"abc");
        store
            .put(hash, &format!("{hash}.a.1.part"), b"abc")
            .unwrap();
        store
            .put(hash, &format!("{hash}.b.1.part"), b"abc")
            .unwrap();
        let names: Vec<String> = std::fs::read_dir(folder.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names, [hash.to_string()]);
        let path = folder.path().to_owned();
        assert_eq!(path.bytes(hash).unwrap().as_deref(), Some(&b"abc"[..]));
    }

    /// A writer that loses the race, its part file written after another
    /// writer checked and before that writer's rename, finds the name taken:
    /// it deletes its own part file and never replaces the file there, even
    /// one whose bytes do not match, which the loader's rule then finds not
    /// good.
    #[test]
    fn the_loser_of_a_race_deletes_its_part_and_replaces_nothing() {
        let folder = TempFolder::new("blob-folder-race");
        let hash = hash_of(b"abc");
        let name = folder.path().join(hash.to_string());
        std::fs::write(&name, b"torn").unwrap();
        let part = folder.path().join(format!("{hash}.b.1.part"));
        std::fs::write(&part, b"abc").unwrap();
        super::settle(&part, &name).unwrap();
        assert!(!part.exists());
        assert_eq!(std::fs::read(&name).unwrap(), b"torn");
    }

    /// A store into a folder that does not exist fails with why, so that
    /// its recorder stops rather than name what it did not keep.
    #[test]
    fn a_store_that_cannot_write_fails() {
        let folder = TempFolder::new("blob-folder-missing");
        let store = BlobFolder::new(folder.path().join("missing"));
        let hash = hash_of(b"abc");
        let why = store.put(hash, "x.part", b"abc").unwrap_err();
        assert!(why.contains("x.part"), "{why}");
    }
}
