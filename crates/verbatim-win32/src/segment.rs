//! A recording's segment files (`books/dev/src/explanation/design/recording.md`, "The format"):
//! each created new at its full size, mapped whole, and every page touched
//! before it is handed to the thread that appends to it, so that no line's
//! thread makes a page's first touch. Lines copied into the view survive the
//! process's end, whatever ends it: they are in the system's cache, which
//! writes them to the file.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::io::AsRawHandle as _;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{CloseHandle, HANDLE, WIN32_ERROR};
use windows::Win32::Storage::FileSystem::{MOVE_FILE_FLAGS, MoveFileExW};
use windows::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, PAGE_READWRITE,
    UnmapViewOfFile,
};
use windows::core::HSTRING;

/// A segment's size: 64 MiB.
pub const SEGMENT_BYTES: usize = 64 << 20;

/// The stride at which a new segment's pages are touched: no Windows page
/// is smaller.
const PAGE: usize = 4096;

/// Renames the file `from` to `to`, refusing a name that exists, so that a
/// name appears only over whole bytes and is never replaced: a recording's
/// blob store's rename (`books/dev/src/explanation/design/recording.md`, "The format"). `std`'s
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

/// A segment file just created with `CREATE_NEW`, not yet mapped: for the
/// guardian's first, the folder's take, checked before anything is mapped.
#[derive(Debug)]
pub struct NewSegment {
    file: File,
    path: PathBuf,
}

/// Creates the segment file at `path`, refusing a name that exists.
///
/// # Errors
///
/// The file exists already, or cannot be created.
pub fn create_new(path: &Path) -> io::Result<NewSegment> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(path)?;
    Ok(NewSegment {
        file,
        path: path.to_owned(),
    })
}

/// Creates the segment file at `path` and maps it ([`NewSegment::map`]).
///
/// # Errors
///
/// As [`create_new`] and [`NewSegment::map`].
pub fn make(path: &Path) -> io::Result<Mapped> {
    create_new(path)?.map()
}

impl NewSegment {
    /// Its path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Closes and deletes the file, as a declined take or a failed start
    /// does.
    ///
    /// # Errors
    ///
    /// The file could not be deleted.
    pub fn delete(self) -> io::Result<()> {
        let Self { file, path } = self;
        drop(file);
        std::fs::remove_file(path)
    }

    /// Sizes the file to [`SEGMENT_BYTES`], maps it whole, and writes a zero
    /// once to each of its pages. On a failure the file is closed and
    /// deleted, so a segment that could not be made leaves no file.
    ///
    /// # Errors
    ///
    /// Sizing or mapping failed; a failure to delete the file is added to
    /// the error's text.
    pub fn map(self) -> io::Result<Mapped> {
        match map_file(&self.file) {
            Ok((mapping, view)) => {
                let Self { file, path } = self;
                let mapped = Mapped {
                    view,
                    mapping,
                    file,
                    path,
                    written: 0,
                };
                mapped.touch();
                Ok(mapped)
            }
            Err(error) => {
                let path = self.path.clone();
                match self.delete() {
                    Ok(()) => Err(error),
                    Err(deleted) => Err(io::Error::new(
                        error.kind(),
                        format!(
                            "{error}; {} could not be deleted: {deleted}",
                            path.display()
                        ),
                    )),
                }
            }
        }
    }
}

/// Sizes `file` and maps it whole for writing.
fn map_file(file: &File) -> io::Result<(HANDLE, MEMORY_MAPPED_VIEW_ADDRESS)> {
    let size = u64::try_from(SEGMENT_BYTES).map_err(io::Error::other)?;
    file.set_len(size)?;
    let raw = HANDLE(file.as_raw_handle());
    // SAFETY: `raw` is the open file's handle, which outlives the call; the
    // mapping it returns is owned by the caller and closed once.
    let mapping = unsafe { CreateFileMappingW(raw, None, PAGE_READWRITE, 0, 0, None) }
        .map_err(io::Error::from)?;
    // SAFETY: `mapping` is the mapping just made, mapped whole for writing.
    let view = unsafe { MapViewOfFile(mapping, FILE_MAP_WRITE, 0, 0, SEGMENT_BYTES) };
    if view.Value.is_null() {
        let error = io::Error::last_os_error();
        // SAFETY: the mapping just made, closed once here.
        let _ = unsafe { CloseHandle(mapping) };
        return Err(error);
    }
    Ok((mapping, view))
}

/// A segment mapped whole: its file, its view, and how much is written.
/// It is used by one thread at a time, moved whole between them, and its
/// drop unmaps the view and closes the file.
#[derive(Debug)]
pub struct Mapped {
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    mapping: HANDLE,
    file: File,
    path: PathBuf,
    written: usize,
}

// SAFETY: the view and the mapping are owned by this value alone and used
// only through it; moving it to another thread moves the only access.
unsafe impl Send for Mapped {}

impl Mapped {
    /// Its path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The bytes written so far.
    #[must_use]
    pub fn written(&self) -> usize {
        self.written
    }

    /// The bytes left.
    #[must_use]
    pub fn room(&self) -> usize {
        SEGMENT_BYTES.saturating_sub(self.written)
    }

    /// Unmaps it, closes it and deletes its file, as a recorder's failed
    /// start does.
    ///
    /// # Errors
    ///
    /// The file could not be deleted.
    pub fn delete(self) -> io::Result<()> {
        let path = self.path.clone();
        drop(self);
        std::fs::remove_file(path)
    }

    /// Copies `bytes` after what is written, if they fit; whether they did.
    pub fn write(&mut self, bytes: &[u8]) -> bool {
        if bytes.len() > self.room() {
            return false;
        }
        // SAFETY: the view is `SEGMENT_BYTES` long and mapped for writing
        // while this value lives; `written + bytes.len()` is within it, and
        // `bytes` cannot overlap a view only this value reaches.
        let at = unsafe { self.view.Value.cast::<u8>().add(self.written) };
        // SAFETY: `at` is in the view, with room for `bytes`, which cannot
        // overlap a view only this value reaches.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), at, bytes.len()) };
        self.written = self.written.saturating_add(bytes.len());
        true
    }

    /// Writes a zero once to each page, so that the pages are in memory
    /// before any line's thread writes to them.
    fn touch(&self) {
        let base = self.view.Value.cast::<u8>();
        for offset in (0..SEGMENT_BYTES).step_by(PAGE) {
            // SAFETY: `offset` is within the view.
            let page = unsafe { base.add(offset) };
            // SAFETY: the page is mapped for writing; a volatile write so
            // that the touch is made.
            unsafe { page.write_volatile(0) };
        }
    }
}

impl Drop for Mapped {
    fn drop(&mut self) {
        // SAFETY: the view and the mapping this value owns, released once,
        // here; the file closes after, with its own drop.
        let _ = unsafe { UnmapViewOfFile(self.view) };
        // SAFETY: the mapping this value owns, closed once, after its view.
        let _ = unsafe { CloseHandle(self.mapping) };
        let _ = &self.file;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("verbatim-segment-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    /// A made segment is its full size, takes lines up to its end, and
    /// keeps them in the file once dropped; a name that exists is refused
    /// and the file left unchanged.
    #[test]
    fn a_segment_holds_its_lines_and_refuses_a_name_that_exists() {
        let dir = folder("lines");
        let path = dir.join("core-1-1-1.jsonl");
        let mut mapped = make(&path).unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().len(),
            SEGMENT_BYTES as u64
        );
        assert!(mapped.write(b"one\n"));
        assert!(!mapped.write(&vec![b'x'; SEGMENT_BYTES]));
        assert_eq!(mapped.written(), 4);
        assert!(make(&path).is_err());
        drop(mapped);
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[..5], b"one\n\0");
        assert!(create_new(&path).is_err());
        let declined = create_new(&dir.join("guardian-1.jsonl")).unwrap();
        declined.delete().unwrap();
        assert!(!dir.join("guardian-1.jsonl").exists());
        std::fs::remove_dir_all(&dir).unwrap();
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
