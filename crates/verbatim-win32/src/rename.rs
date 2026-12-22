//! A rename that replaces nothing.

use std::io;
use std::path::Path;

use windows::Win32::Foundation::WIN32_ERROR;
use windows::Win32::Storage::FileSystem::{MOVE_FILE_FLAGS, MoveFileExW};
use windows::core::HSTRING;

/// Renames the file `from` to `to`, refusing a name that exists, so that a
/// name appears only over whole bytes and is never replaced: a dump's
/// rename. `std`'s
/// rename replaces an existing file on Windows.
///
/// # Errors
///
/// [`io::ErrorKind::AlreadyExists`] when `to` exists, or why the rename
/// failed.
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    let from = HSTRING::from(from.as_os_str());
    let to = HSTRING::from(to.as_os_str());
    // SAFETY: both names are null-terminated strings that live across the
    // call, and no flag lets it replace or copy across volumes.
    unsafe { MoveFileExW(&from, &to, MOVE_FILE_FLAGS(0)) }.map_err(|error| {
        // A Win32 error is given back as its own code, so that its kind,
        // such as `AlreadyExists`, is `std`'s.
        match WIN32_ERROR::from_error(&error) {
            Some(code) => io::Error::from_raw_os_error(code.0.cast_signed()),
            None => io::Error::from(error),
        }
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn folder(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("verbatim-rename-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    /// A rename to a free name moves the file; one to a name that exists
    /// is refused as existing, and both files are left as they were, which
    /// `std`'s rename, replacing, would not do.
    #[test]
    fn a_rename_never_replaces_a_name_that_exists() {
        let dir = folder("rename");
        let (part, name) = (dir.join("a.part"), dir.join("a"));
        std::fs::write(&part, b"one").unwrap();
        rename_new(&part, &name).unwrap();
        assert!(!part.exists());
        assert_eq!(std::fs::read(&name).unwrap(), b"one");
        std::fs::write(&part, b"two").unwrap();
        let refused = rename_new(&part, &name).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists, "{refused}");
        assert_eq!(std::fs::read(&name).unwrap(), b"one");
        assert_eq!(std::fs::read(&part).unwrap(), b"two");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
