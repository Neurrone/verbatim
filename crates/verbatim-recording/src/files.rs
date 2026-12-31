//! The files a process reads while it runs, read from its disk with `std`:
//! [`disk`], the only way to them, since the live [`FilesApi`] under it is this
//! module's own, so that each read is an input line.

use std::convert::Infallible;
use std::path::PathBuf;

use crate::start::FileRead;
use crate::utf16::Utf16;
use verbatim_windows_calls::api::{
    EntryKind, FilesApi, FilesObjects, FolderEntry, FolderRead, Misses, Recorded,
};

use crate::recorder::Recorder;
#[cfg(not(any(test, feature = "test-support")))]
use raw::Disk;

/// The live API, for a test or a tool that reads files with no recorder.
#[cfg(any(test, feature = "test-support"))]
pub use raw::Disk;

mod raw {
    /// The process's disk.
    #[derive(Clone, Copy, Debug, Default)]
    pub struct Disk;
}

/// The process's disk, each read of it written by `recorder`.
#[must_use]
pub fn disk(
    recorder: &'static Recorder,
) -> impl FilesApi<Miss = Infallible, Blob: AsRef<[u8]>> + Send + 'static {
    Recorded::new(Disk, recorder)
}

impl Misses for Disk {
    type Miss = Infallible;
}

impl verbatim_windows_calls::api::Live for Disk {}

impl FilesObjects for Disk {
    type Blob = Vec<u8>;
}

impl FilesApi for Disk {
    fn read(&mut self, path: &Utf16) -> Result<FileRead<Vec<u8>>, Infallible> {
        Ok(FileRead::of(path_of(path).and_then(std::fs::read)))
    }

    fn list(&mut self, folder: &Utf16) -> Result<FolderRead, Infallible> {
        let listed = path_of(folder)
            .and_then(std::fs::read_dir)
            .and_then(|entries| {
                entries
                    .map(|entry| {
                        let entry = entry?;
                        let name = name_of(&entry.file_name())?;
                        let kind = entry.file_type()?;
                        let kind = if kind.is_file() {
                            EntryKind::File
                        } else if kind.is_dir() {
                            EntryKind::Folder
                        } else {
                            EntryKind::Other
                        };
                        Ok(FolderEntry { name, kind })
                    })
                    .collect::<std::io::Result<Vec<_>>>()
            });
        Ok(match listed {
            Ok(entries) => FolderRead::Entries(entries),
            Err(error) => match error.raw_os_error() {
                Some(code) => FolderRead::Code(code),
                None => FolderRead::Text(Utf16::from(error.to_string().as_str())),
            },
        })
    }
}

/// The path `units` name, or the error of units that name none here: on
/// Windows every string of units is a path.
fn path_of(units: &Utf16) -> std::io::Result<PathBuf> {
    units
        .path()
        .ok_or_else(|| std::io::Error::other("the path is not text on this system"))
}

/// A folder entry's name, or the error of a name that is not text here: on
/// Windows every name is its units.
fn name_of(name: &std::ffi::OsStr) -> std::io::Result<Utf16> {
    Utf16::of_path(name.as_ref())
        .ok_or_else(|| std::io::Error::other("a name in the folder is not text on this system"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_lists_its_files_and_folders_and_a_file_reads_its_bytes() {
        let temp = verbatim_test_temp::TempFolder::new("recording-files");
        let folder = temp.path();
        std::fs::create_dir(folder.join("de")).expect("a folder is made");
        std::fs::write(folder.join("beep.wav"), b"RIFF").expect("a file is written");
        let units = |path: &std::path::Path| Utf16::of_path(path).expect("text");

        let FolderRead::Entries(mut entries) = Disk.list(&units(folder)).expect("live") else {
            panic!("the folder lists");
        };
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(
            entries,
            [
                FolderEntry {
                    name: Utf16::from("beep.wav"),
                    kind: EntryKind::File
                },
                FolderEntry {
                    name: Utf16::from("de"),
                    kind: EntryKind::Folder
                },
            ]
        );
        let read = Disk.read(&units(&folder.join("beep.wav"))).expect("live");
        assert_eq!(read.read().expect("read"), b"RIFF");
        let absent = Disk.read(&units(&folder.join("absent.wav"))).expect("live");
        assert_eq!(
            absent.read().expect_err("absent").kind(),
            std::io::ErrorKind::NotFound
        );
        let file = Disk.list(&units(&folder.join("beep.wav"))).expect("live");
        assert!(matches!(file, FolderRead::Code(_)), "{file:?}");
    }
}
