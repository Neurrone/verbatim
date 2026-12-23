//! The files this crate reads, each through a [`FilesApi`]: Core's shell's
//! reads are inputs that its recording holds, and a file is looked for only by
//! reading it, so that a missing one is recorded too.

use std::io;
use std::path::Path;

use verbatim_windows_calls::api::{EntryKind, FilesApi, FolderRead};
use verbatim_windows_calls::utf16::Utf16;

/// The bytes of the file at `path`, or none when there is no such file.
///
/// # Errors
///
/// The read's error, or that the path is not text or a replay's recording
/// lacks the read.
pub fn read<F: FilesApi<Blob: AsRef<[u8]>>>(
    files: &mut F,
    path: &Path,
) -> io::Result<Option<Vec<u8>>> {
    let read = files
        .read(&units(path)?)
        .map_err(|miss| unanswered(path, miss))?;
    if read.is_missing() {
        return Ok(None);
    }
    read.read().map(Some)
}

/// As [`read`], as text, with bytes that are not UTF-8 an error.
///
/// # Errors
///
/// As [`read`].
pub fn text<F: FilesApi<Blob: AsRef<[u8]>>>(
    files: &mut F,
    path: &Path,
) -> io::Result<Option<String>> {
    let utf8 = |bytes| {
        String::from_utf8(bytes).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    };
    read(files, path)?.map(utf8).transpose()
}

/// The names of the folders in `folder` that are text, none when it cannot be
/// listed.
pub fn folders<F: FilesApi>(files: &mut F, folder: &Path) -> Vec<String> {
    let listed = units(folder)
        .ok()
        .and_then(|folder| files.list(&folder).ok());
    let Some(FolderRead::Entries(entries)) = listed else {
        return Vec::new();
    };
    entries
        .into_iter()
        .filter(|entry| entry.kind == EntryKind::Folder)
        .filter_map(|entry| Some(entry.name.path()?.to_str()?.to_owned()))
        .collect()
}

/// Whether `path` is a folder, by the list of the folder it is in.
pub fn is_folder<F: FilesApi>(files: &mut F, path: &Path) -> bool {
    let (Some(parent), Some(name)) = (
        path.parent(),
        path.file_name().and_then(|name| name.to_str()),
    ) else {
        return false;
    };
    let named = |folder: &String| folder.eq_ignore_ascii_case(name);
    folders(files, parent).iter().any(named)
}

fn units(path: &Path) -> io::Result<Utf16> {
    Utf16::of_path(path).ok_or_else(|| io::Error::other("the path is not text on this system"))
}

fn unanswered(path: &Path, miss: impl std::fmt::Debug) -> io::Error {
    io::Error::other(format!(
        "the recording does not answer the read of {}: {miss:?}",
        path.display()
    ))
}
